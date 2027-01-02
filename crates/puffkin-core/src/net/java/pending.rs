use std::{
    net::SocketAddr,
    num::NonZero,
    sync::{Arc, Weak},
};

use bytes::Bytes;
use crossbeam::atomic::AtomicCell;
use puffkin_config::networking::compression::CompressionInfo;
use puffkin_data::packet::CURRENT_MC_VERSION;
use puffkin_java_multiversion::{connection_packet_from_current, connection_packet_to_current};
use puffkin_protocol::{
    ClientPacket, ConnectionState, PacketDecodeError, RawPacket, ServerPacket,
    codec::var_int::VarInt,
    java::{
        client::config::{CConfigDisconnect, CConfigKeepAlive},
        client::login::CLoginDisconnect,
        client::play::CPlayDisconnect,
        packet_decoder::{DecryptionReader, TCPNetworkDecoder},
        packet_encoder::TCPNetworkEncoder,
        server::config::{
            ResourcePackResponseResult, SAcceptCodeOfConduct, SAcknowledgeFinishConfig,
            SClientInformationConfig, SConfigCookieResponse, SConfigPong, SConfigResourcePack,
            SKeepAlive, SKnownPacks, SPluginMessage,
        },
    },
    packet::MultiVersionJavaPacket,
    ser::{NetworkReadExt, NetworkReadSliceExt, NetworkWriteExt, ReadingError},
};
use puffkin_util::{Hand, text::TextComponent, version::JavaMinecraftVersion};
use tokio::{
    io::{AsyncBufReadExt, BufReader, BufWriter},
    net::TcpStream,
};
use tokio_util::sync::CancellationToken;
use tracing::{debug, error, warn};
use uuid::Uuid;

use crate::{
    entity::player::{ChatMode, TransferArrival},
    net::{
        EncryptionError, GameProfile, PacketHandlerResult, PacketRateLimiter, PlayerConfig,
        can_not_join,
    },
    plugin::server::packet::{
        JavaConnectionPacketReceivedEvent, JavaConnectionPacketSentEvent,
        JavaPendingPacketReceivedEvent, JavaPendingPacketSentEvent,
    },
    server::{
        ReservedSession, Server,
        session_key_exchange::{SessionKeyExchange, StreamKeys},
    },
};

use super::{
    JavaClient, JavaReadHalf, JavaWriteHalf,
    block_mod::Described,
    client_packs::ClientPack,
    hand_over::PlaySession,
    movable_socket::{self, MovableSocket},
    resource_packs::ResourcePackFolder,
    seamless_transfer::PreparedChunks,
};

const BRAND_CHANNEL_PREFIX: &str = "minecraft:brand";

/// How long a connection may stay silent before login finishes.
///
/// Once a player is in game, [`JavaClient::progress_player_packets`] keeps the
/// connection honest with keep-alives. Nothing plays that role beforehand, and
/// accepted sockets have no TCP keep-alive either, so a peer that stops talking
/// without closing would otherwise hold its descriptor for the lifetime of the
/// server. The timer covers silence rather than the whole handshake: it is reset
/// on every packet, so a slow but progressing login is never cut off.
const HANDSHAKE_IDLE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// `ServerCommonPacketListenerImpl.LATENCY_CHECK_INTERVAL`. In the configuration phase a client
/// can be silent for long, such as while it downloads a resource pack, and it leaves after 30
/// seconds without data itself.
pub(super) const LATENCY_CHECK_INTERVAL: std::time::Duration = std::time::Duration::from_secs(15);

pub struct PendingConnection {
    pub id: u64,
    pub address: SocketAddr,
    pub server_address: String,
    pub server_port: u16,
    pub version: AtomicCell<JavaMinecraftVersion>,
    /// Whether a plugin converts this client's packets in the packet events, instead of the
    /// server itself.
    pub translated_by_plugin: bool,
    pub connection_state: AtomicCell<ConnectionState>,
    pub close_token: CancellationToken,
    pub network_writer: TCPNetworkEncoder<BufWriter<JavaWriteHalf>>,
    pub network_reader: TCPNetworkDecoder<BufReader<JavaReadHalf>>,
    pub gameprofile: Option<GameProfile>,
    pub config: Option<PlayerConfig>,
    pub brand: Option<String>,
    /// Set if the client has our mod for added blocks.
    pub(super) block_mod: Option<Described>,
    pub packet_limiter: PacketRateLimiter,
    pub verify_token: Option<[u8; 4]>,
    pub session_key_exchange: Option<SessionKeyExchange>,
    pub vine_challenge: Option<[u8; 16]>,
    pub velocity_message_id: Option<i32>,
    /// Whether a login was started. Used to reject a second `SLoginStart`, which
    /// would otherwise replace an already authenticated profile.
    pub login_started: bool,
    /// Whether `CLoginSuccess` has been sent, mirroring vanilla's
    /// `State::PROTOCOL_SWITCHING`. Login acknowledgement is only valid after it.
    pub login_success_sent: bool,
    /// The verified stream keys, switched on once the client answers `CApplyOptions`.
    pub pending_stream_keys: Option<StreamKeys>,
    /// Compression announced to the client, switched on at login acknowledgement.
    pub requested_compression: Option<CompressionInfo>,
    /// Whether the client was asked which packs it brings along from another server.
    pub awaiting_pack_cookie: bool,
    /// Whether the client may still have packs of another server that this one does not know.
    pub has_unknown_packs: bool,
    /// The resource packs that the client has or was told to load.
    pub resource_packs: Vec<ClientPack>,
    /// Those of them it has not finished with yet.
    pub awaited_resource_packs: Vec<Uuid>,
    /// Whether the known packs exchange was started. It runs once, like a vanilla config task.
    pub known_packs_started: bool,
    /// Whether `CKnownPacks` was sent and its answer is still awaited.
    pub awaiting_known_packs: bool,
    /// Whether `CFinishConfig` was sent. `SAcknowledgeFinishConfig` is only valid after it.
    pub finish_config_sent: bool,
    /// `None` for an in-memory connection.
    pub socket: Option<MovableSocket>,
    /// Set for a player who stays in the world across a hot restart.
    pub resumed: Option<Box<PlaySession>>,
    /// Where the relay in front of this server takes requests to lead the connection elsewhere.
    pub relay: Option<String>,
    /// The place that is kept for a player who another server sent.
    pub session: Option<ReservedSession>,
    /// The chunks around them.
    pub prepared_chunks: Option<PreparedChunks>,
    pub arrival: Option<TransferArrival>,
    /// For the connection packet events.
    server: Weak<Server>,
}

impl PendingConnection {
    #[must_use]
    pub fn new(
        tcp_stream: TcpStream,
        address: SocketAddr,
        id: u64,
        packet_limiter: PacketRateLimiter,
        server: Weak<Server>,
    ) -> Self {
        let (socket, read, write) = movable_socket::split(tcp_stream);
        Self {
            socket: Some(socket),
            ..Self::from_transport(
                Box::new(read),
                Box::new(write),
                address,
                id,
                packet_limiter,
                server,
            )
        }
    }

    /// A connection over any byte stream, such as the in-memory pipe of an integrated server.
    #[must_use]
    pub fn from_transport(
        read: JavaReadHalf,
        write: JavaWriteHalf,
        address: SocketAddr,
        id: u64,
        packet_limiter: PacketRateLimiter,
        server: Weak<Server>,
    ) -> Self {
        Self {
            id,
            address,
            server_address: String::new(),
            server_port: 0,
            version: AtomicCell::new(CURRENT_MC_VERSION),
            translated_by_plugin: false,
            connection_state: AtomicCell::new(ConnectionState::HandShake),
            close_token: CancellationToken::new(),
            network_writer: TCPNetworkEncoder::new(BufWriter::new(write)),
            network_reader: TCPNetworkDecoder::new(BufReader::new(read)),
            gameprofile: None,
            config: None,
            brand: None,
            block_mod: None,
            packet_limiter,
            login_started: false,
            login_success_sent: false,
            awaiting_pack_cookie: false,
            has_unknown_packs: false,
            resource_packs: Vec::new(),
            awaited_resource_packs: Vec::new(),
            known_packs_started: false,
            awaiting_known_packs: false,
            finish_config_sent: false,
            pending_stream_keys: None,
            requested_compression: None,
            verify_token: None,
            session_key_exchange: None,
            vine_challenge: None,
            velocity_message_id: None,
            socket: None,
            resumed: None,
            relay: None,
            session: None,
            prepared_chunks: None,
            arrival: None,
            server,
        }
    }

    pub fn close(&self) {
        self.close_token.cancel();
    }

    pub fn is_closed(&self) -> bool {
        self.close_token.is_cancelled()
    }

    pub async fn await_close_interrupt(&self) {
        self.close_token.cancelled().await;
    }

    pub async fn set_encryption(&mut self, keys: &StreamKeys) -> Result<(), EncryptionError> {
        // Drain all unencrypted outgoing bytes before switching the wire cipher.
        // A failed flush is fatal; the client must not see mixed wire modes.
        self.network_writer
            .flush()
            .await
            .map_err(|err| EncryptionError::UnencryptedFlushFailed(err.to_string()))?;
        self.network_writer
            .set_encryption(&keys.outbound_key, &keys.outbound_iv)
            .map_err(|_| EncryptionError::AlreadyEncrypted)?;
        self.network_reader
            .set_encryption(&keys.inbound_key, &keys.inbound_iv)
            .map_err(|_| EncryptionError::AlreadyEncrypted)?;
        Ok(())
    }

    pub fn set_compression(&mut self, compression: &CompressionInfo) {
        if compression.level > 9 {
            error!("Invalid compression level! Clients will not be able to read this!");
        }

        self.network_reader
            .set_compression(compression.threshold as usize);

        self.network_writer
            .set_compression((compression.threshold as usize, compression.level));
    }

    pub async fn get_packet(&mut self) -> Option<RawPacket> {
        let close_token = self.close_token.clone();
        let idle_timeout = tokio::time::sleep(HANDSHAKE_IDLE_TIMEOUT);
        tokio::pin!(idle_timeout);
        let packet_result = loop {
            tokio::select! {
                () = close_token.cancelled() => {
                    debug!("Canceling pending connection packet processing");
                    return None;
                },
                () = &mut idle_timeout => {
                    debug!(
                        "Client {} sent nothing for {}s before finishing login, dropping it",
                        self.id,
                        HANDSHAKE_IDLE_TIMEOUT.as_secs()
                    );
                    return None;
                },
                () = tokio::time::sleep(LATENCY_CHECK_INTERVAL),
                    if self.connection_state.load() == ConnectionState::Config =>
                {
                    self.send_packet_now(&CConfigKeepAlive::new(0)).await;
                },
                res = self.network_reader.get_raw_packet() => break res,
            }
        };

        match packet_result {
            Ok(packet) => Some(packet),
            Err(err) => {
                if !matches!(err, PacketDecodeError::ConnectionClosed) {
                    debug!("Failed to decode packet from client {}: {}", self.id, err);
                    let text = format!("Error while reading incoming packet {err}");
                    self.kick(TextComponent::text(text)).await;
                }
                None
            }
        }
    }

    /// Server for the connection packet events, only for clients a plugin translates.
    fn translating_server(&self) -> Option<Arc<Server>> {
        if !self.translated_by_plugin || self.connection_state.load() == ConnectionState::HandShake
        {
            return None;
        }
        self.server.upgrade()
    }

    /// The client's version if the server translates its packets.
    fn translated_version(&self) -> Option<JavaMinecraftVersion> {
        let version = self.version.load();
        (version != CURRENT_MC_VERSION
            && !self.translated_by_plugin
            && self.connection_state.load() != ConnectionState::HandShake)
            .then_some(version)
    }

    /// Clients before 26.4 log in with RSA and a verify token instead of the key exchange.
    pub(super) fn uses_rsa_login(&self) -> bool {
        self.version.load() < JavaMinecraftVersion::V_26_4
    }

    /// The layout of the encryption request and response. The current packets have no field for
    /// the RSA verify token, so an RSA login uses 26.3's.
    pub(super) fn encryption_layout(&self) -> JavaMinecraftVersion {
        if self.uses_rsa_login() {
            JavaMinecraftVersion::V_26_3
        } else {
            CURRENT_MC_VERSION
        }
    }

    /// Encoded as `CURRENT_MC_VERSION` and translated for older clients.
    pub async fn send_packet_now<P: ClientPacket>(&mut self, packet: &P) {
        self.send_packet_now_as(packet, CURRENT_MC_VERSION).await;
    }

    /// [`Self::send_packet_now`] with the packet encoded as `layout`.
    pub(super) async fn send_packet_now_as<P: ClientPacket>(
        &mut self,
        packet: &P,
        layout: JavaMinecraftVersion,
    ) {
        let mut packet_buf = Vec::new();
        if let Err(err) = JavaClient::write_packet_for_version(packet, layout, &mut packet_buf) {
            error!("Failed to write packet: {err:?}");
            return;
        }
        let Some(packet) = self.observe_outgoing(Bytes::from(packet_buf)).await else {
            return;
        };
        let (payload, extras) = self.translate_outgoing(packet).await;
        if let Some(payload) = payload
            && let Err(err) = self.network_writer.write_packet(payload).await
        {
            warn!("Failed to send packet to client {}: {}", self.id, err);
            self.close();
            return;
        }
        for extra in extras {
            if let Err(err) = self.network_writer.write_packet(extra).await {
                warn!("Failed to send extra packet to client {}: {}", self.id, err);
                self.close();
                return;
            }
        }
        if let Err(err) = self.network_writer.flush().await {
            warn!("Failed to flush packet for client {}: {}", self.id, err);
            self.close();
        }
    }

    fn frame_raw_packet(packet_id: i32, payload: &[u8]) -> Option<Bytes> {
        let mut framed = Vec::with_capacity(5 + payload.len());
        framed.write_var_int(&VarInt(packet_id)).ok()?;
        framed.extend_from_slice(payload);
        Some(framed.into())
    }

    fn logged_in_player(&self) -> Option<Uuid> {
        let profile = self.gameprofile.as_ref()?;
        self.login_success_sent.then_some(profile.id)
    }

    /// `JavaPendingPacketSentEvent`. `None` when cancelled.
    async fn observe_outgoing(&self, packet: Bytes) -> Option<Bytes> {
        let Some(server) = self.server.upgrade() else {
            return Some(packet);
        };
        if !server
            .plugin_manager
            .has_handlers::<JavaPendingPacketSentEvent>()
        {
            return Some(packet);
        }
        let mut reader = &packet[..];
        let Ok(packet_id) = reader.get_var_int() else {
            return Some(packet);
        };
        let event = JavaPendingPacketSentEvent::new(
            self.id,
            self.address,
            self.version.load(),
            self.logged_in_player(),
            self.connection_state.load(),
            packet_id.0,
            packet.slice(packet.len() - reader.len()..),
        );
        let event = server.plugin_manager.fire(&server, event).await;
        if event.cancelled {
            return None;
        }
        Self::frame_raw_packet(event.packet_id, &event.payload)
    }

    /// `JavaPendingPacketReceivedEvent`. `None` when cancelled.
    async fn observe_incoming(&self, packet: RawPacket) -> Option<RawPacket> {
        let Some(server) = self.server.upgrade() else {
            return Some(packet);
        };
        if !server
            .plugin_manager
            .has_handlers::<JavaPendingPacketReceivedEvent>()
        {
            return Some(packet);
        }
        let event = JavaPendingPacketReceivedEvent::new(
            self.id,
            self.address,
            self.version.load(),
            self.logged_in_player(),
            self.connection_state.load(),
            packet.id,
            packet.payload,
        );
        let event = server.plugin_manager.fire(&server, event).await;
        (!event.cancelled).then_some(RawPacket {
            id: event.packet_id,
            payload: event.payload,
        })
    }

    /// The packet as the client reads it, and what a plugin sends along. The packet is `None` when
    /// the client has no such packet or a `JavaConnectionPacketSentEvent` was cancelled.
    async fn translate_outgoing(&self, packet_data: Bytes) -> (Option<Bytes>, Vec<Bytes>) {
        if let Some(version) = self.translated_version() {
            let mut payload = &packet_data[..];
            let translated = payload.get_var_int().ok().and_then(|id| {
                connection_packet_from_current(self.connection_state.load(), id.0, payload, version)
            });
            let packet = translated.and_then(|(id, payload)| Self::frame_raw_packet(id, &payload));
            return (packet, Vec::new());
        }
        let Some(server) = self.translating_server() else {
            return (Some(packet_data), Vec::new());
        };
        if !server
            .plugin_manager
            .has_handlers::<JavaConnectionPacketSentEvent>()
        {
            return (Some(packet_data), Vec::new());
        }

        let mut reader = &packet_data[..];
        let Ok(packet_id) = reader.get_var_int() else {
            return (Some(packet_data), Vec::new());
        };
        let payload = packet_data.slice(packet_data.len() - reader.len()..);
        let mut event = JavaConnectionPacketSentEvent::new(
            self.id,
            self.version.load(),
            self.connection_state.load(),
            packet_id.0,
            payload,
        );
        event = server.plugin_manager.fire(&server, event).await;
        let extras = event
            .extra_packets
            .iter()
            .filter_map(|(id, payload)| Self::frame_raw_packet(*id, payload))
            .collect();
        if event.cancelled {
            return (None, extras);
        }

        (
            Self::frame_raw_packet(event.packet_id, &event.payload),
            extras,
        )
    }

    /// The client's packet in the current format. `None` when the current version has no such
    /// packet or a `JavaConnectionPacketReceivedEvent` was cancelled.
    pub(super) async fn translate_incoming(&self, packet: &RawPacket) -> Option<RawPacket> {
        if let Some(version) = self.translated_version() {
            let state = self.connection_state.load();
            let (id, payload) =
                connection_packet_to_current(state, packet.id, &packet.payload, version)?;
            return Some(RawPacket {
                id,
                payload: payload.into(),
            });
        }
        let unchanged = || RawPacket {
            id: packet.id,
            payload: packet.payload.clone(),
        };
        let Some(server) = self.translating_server() else {
            return Some(unchanged());
        };
        if !server
            .plugin_manager
            .has_handlers::<JavaConnectionPacketReceivedEvent>()
        {
            return Some(unchanged());
        }

        let mut event = JavaConnectionPacketReceivedEvent::new(
            self.id,
            self.version.load(),
            self.connection_state.load(),
            packet.id,
            packet.payload.clone(),
        );
        event = server.plugin_manager.fire(&server, event).await;
        (!event.cancelled).then(|| RawPacket {
            id: event.packet_id,
            payload: event.payload,
        })
    }

    pub async fn kick(&mut self, reason: TextComponent) {
        match self.connection_state.load() {
            ConnectionState::Login => {
                self.send_packet_now(&CLoginDisconnect::new(
                    serde_json::to_string(&reason.0).unwrap_or_else(|_| String::new()),
                ))
                .await;
            }
            ConnectionState::Config => {
                self.send_packet_now(&CConfigDisconnect::new(&reason.get_text()))
                    .await;
            }
            ConnectionState::Play => {
                self.send_packet_now(&CPlayDisconnect::new(&reason)).await;
            }
            _ => {}
        }
        debug!("Closing connection for {}", self.id);
        self.close();
    }

    async fn read_haproxy_header(&mut self) -> bool {
        let Some(reader) = self.network_reader.reader_mut() else {
            return false;
        };
        let close_token = self.close_token.clone();
        let result = tokio::select! {
            () = close_token.cancelled() => {
                debug!("Canceling pending connection HAProxy header read");
                return false;
            },
            () = tokio::time::sleep(HANDSHAKE_IDLE_TIMEOUT) => {
                debug!(
                    "Client {} sent no HAProxy header for {}s, dropping it",
                    self.id,
                    HANDSHAKE_IDLE_TIMEOUT.as_secs()
                );
                return false;
            },
            res = crate::net::proxy::haproxy::read_header(reader) => res,
        };

        match result {
            Ok(header) => {
                if let Some(address) = header.address {
                    debug!("Updated address from HAProxy header for client {}", self.id);
                    self.address = address;
                }
                self.relay = header.relay;
                true
            }
            Err(err) => {
                debug!(
                    "Failed to read HAProxy header from client {}: {}",
                    self.id, err
                );
                false
            }
        }
    }

    /// Answers a client that sends an HTTP request instead of a handshake, which is how clients
    /// download resource packs. `false` if it is a normal connection.
    async fn serve_resource_packs(&mut self, folder: &ResourcePackFolder) -> bool {
        let Some(DecryptionReader::None(reader)) = self.network_reader.reader_mut() else {
            return false;
        };
        match tokio::time::timeout(HANDSHAKE_IDLE_TIMEOUT, reader.fill_buf()).await {
            // In a handshake the second byte is the packet ID, which is 0
            Ok(Ok(start)) if start.starts_with(b"GET ") => {}
            Ok(_) => return false,
            Err(_) => {
                self.close();
                return false;
            }
        }
        folder
            .serve(tokio::io::join(reader, self.network_writer.writer_mut()))
            .await;
        true
    }

    pub async fn handle_login_sequence(&mut self, server: &Arc<Server>) -> PacketHandlerResult {
        if self.connection_state.load() == ConnectionState::HandShake {
            let proxy = &server.advanced_config.networking.proxy;
            if proxy.enabled && proxy.haproxy.enabled && !self.read_haproxy_header().await {
                return PacketHandlerResult::Stop;
            }
            if let Some(folder) = server.resource_packs.get()
                && self.serve_resource_packs(folder).await
            {
                return PacketHandlerResult::Stop;
            }
        }

        while let Some(packet) = self.get_packet().await {
            if !self.packet_limiter.check_packet() {
                warn!(
                    "Pending client {} exceeded packet rate limit (rate: {}/s)",
                    self.id,
                    self.packet_limiter.max_rate()
                );
                self.kick(TextComponent::text(
                    server
                        .advanced_config
                        .networking
                        .java
                        .packet_limiter
                        .kick_message
                        .clone(),
                ))
                .await;
                return PacketHandlerResult::Stop;
            }

            match self.handle_packet(server, &packet).await {
                Ok(result) => {
                    if let Some(result) = result {
                        return result;
                    }
                }
                Err(error) => {
                    let text = format!("Error while reading incoming packet {error}");
                    debug!(
                        "Failed to read incoming packet with id {}: {}",
                        packet.id, error
                    );
                    self.kick(TextComponent::text(text)).await;
                }
            }
        }
        PacketHandlerResult::Stop
    }

    pub async fn handle_packet(
        &mut self,
        server: &Arc<Server>,
        packet: &RawPacket,
    ) -> Result<Option<PacketHandlerResult>, ReadingError> {
        let Some(packet) = self.translate_incoming(packet).await else {
            return Ok(None);
        };
        let Some(packet) = self.observe_incoming(packet).await else {
            return Ok(None);
        };
        let packet = &packet;
        match self.connection_state.load() {
            ConnectionState::HandShake => self.handle_handshake_packet(server, packet).await,
            ConnectionState::Status => self.handle_status_packet(server, packet).await,
            ConnectionState::Login | ConnectionState::Transfer => {
                self.handle_login_packet(server, packet).await
            }
            ConnectionState::Config => self.handle_config_packet(server, packet).await,
            ConnectionState::Play => Ok(None),
        }
    }

    async fn handle_handshake_packet(
        &mut self,
        server: &Arc<Server>,
        packet: &RawPacket,
    ) -> Result<Option<PacketHandlerResult>, ReadingError> {
        debug!("Handling handshake group");
        let mut payload = &packet.payload[..];
        match packet.id {
            0 => {
                let handshake = puffkin_protocol::java::server::handshake::SHandShake::read(
                    &mut payload,
                    &CURRENT_MC_VERSION,
                )?;
                if let Some(result) = self.handle_transfer_handshake(server, &handshake).await {
                    return Ok(result);
                }
                self.handle_handshake(server, handshake).await;
                Ok(None)
            }
            _ => Err(ReadingError::Message(format!(
                "Failed to handle packet id {} in Handshake State",
                packet.id
            ))),
        }
    }

    async fn handle_status_packet(
        &mut self,
        server: &Arc<Server>,
        packet: &RawPacket,
    ) -> Result<Option<PacketHandlerResult>, ReadingError> {
        debug!("Handling status group");
        let mut payload = &packet.payload[..];
        let version = CURRENT_MC_VERSION;

        match packet.id {
            id if id == puffkin_protocol::java::server::status::SStatusRequest::to_id(version) => {
                self.handle_status_request(server).await;
                Ok(None)
            }
            id if id
                == puffkin_protocol::java::server::status::SStatusPingRequest::to_id(version) =>
            {
                self.handle_ping_request(
                    puffkin_protocol::java::server::status::SStatusPingRequest::read(
                        &mut payload,
                        &version,
                    )?,
                )
                .await;
                Ok(None)
            }
            _ => Err(ReadingError::Message(format!(
                "Failed to handle java client packet id {} in Status State",
                packet.id
            ))),
        }
    }

    async fn handle_login_packet(
        &mut self,
        server: &Arc<Server>,
        packet: &RawPacket,
    ) -> Result<Option<PacketHandlerResult>, ReadingError> {
        debug!("Handling login group");
        let mut payload = &packet.payload[..];
        let version = CURRENT_MC_VERSION;

        match packet.id {
            id if id == puffkin_protocol::java::server::login::SLoginStart::to_id(version) => {
                Ok(self
                    .handle_login_start(
                        server,
                        puffkin_protocol::java::server::login::SLoginStart::read(
                            &mut payload,
                            &version,
                        )?,
                    )
                    .await)
            }
            id if id
                == puffkin_protocol::java::server::login::SEncryptionResponse::to_id(version) =>
            {
                Ok(self
                    .handle_encryption_response(
                        server,
                        puffkin_protocol::java::server::login::SEncryptionResponse::read(
                            &mut payload,
                            &self.encryption_layout(),
                        )?,
                    )
                    .await)
            }
            id if id
                == puffkin_protocol::java::server::login::SLoginPluginResponse::to_id(version) =>
            {
                Ok(self
                    .handle_plugin_response(
                        server,
                        puffkin_protocol::java::server::login::SLoginPluginResponse::read(
                            &mut payload,
                            &version,
                        )?,
                    )
                    .await)
            }
            id if id
                == puffkin_protocol::java::server::login::SLoginCookieResponse::to_id(version) =>
            {
                self.handle_login_cookie_response(
                    &puffkin_protocol::java::server::login::SLoginCookieResponse::read(
                        &mut payload,
                        &version,
                    )?,
                )
                .await;
                Ok(None)
            }
            id if id == puffkin_protocol::java::server::login::SOptionsApplied::to_id(version) => {
                Ok(self.handle_options_applied(server).await)
            }
            id if id
                == puffkin_protocol::java::server::login::SLoginAcknowledged::to_id(version) =>
            {
                Ok(self.handle_login_acknowledged(server).await)
            }
            _ => Err(ReadingError::Message(format!(
                "Failed to handle packet id {} in Login State",
                packet.id
            ))),
        }
    }

    async fn handle_config_packet(
        &mut self,
        server: &Arc<Server>,
        packet: &RawPacket,
    ) -> Result<Option<PacketHandlerResult>, ReadingError> {
        debug!("Handling config group");
        let mut payload = &packet.payload[..];
        let version = CURRENT_MC_VERSION;

        match packet.id {
            id if id == SClientInformationConfig::to_id(version) => {
                self.handle_client_information_config(SClientInformationConfig::read(
                    &mut payload,
                    &version,
                )?)
                .await;
                Ok(None)
            }
            id if id == SPluginMessage::to_id(version) => {
                self.handle_plugin_message(SPluginMessage::read(&mut payload, &version)?)
                    .await;
                Ok(None)
            }
            id if id == SAcknowledgeFinishConfig::to_id(version) => {
                if !self.finish_config_sent {
                    return Err(ReadingError::Message(
                        "Unexpected finish configuration acknowledgement".into(),
                    ));
                }
                let Some(profile) = self.gameprofile.clone() else {
                    return Ok(Some(PacketHandlerResult::Stop));
                };
                let config = self.config.clone().unwrap_or_default();
                self.connection_state.store(ConnectionState::Play);
                if let Some(reason) = can_not_join(&profile, &self.address, server).await {
                    self.kick(reason).await;
                    Ok(Some(PacketHandlerResult::Stop))
                } else {
                    Ok(Some(PacketHandlerResult::ReadyToPlay(profile, config)))
                }
            }
            id if id == SKnownPacks::to_id(version) => {
                if !std::mem::take(&mut self.awaiting_known_packs) {
                    return Err(ReadingError::Message(
                        "Unexpected known packs response".into(),
                    ));
                }
                self.handle_known_packs(server).await;
                Ok(None)
            }
            id if id == SKeepAlive::to_id(version) => {
                let _keep_alive = SKeepAlive::read(&mut payload, &version)?;
                Ok(None)
            }
            id if id == SConfigResourcePack::to_id(version) => {
                self.handle_resource_pack_response(
                    server,
                    SConfigResourcePack::read(&mut payload, &version)?,
                )
                .await;
                Ok(None)
            }
            id if id == SConfigCookieResponse::to_id(version) => {
                self.handle_config_cookie_response(&SConfigCookieResponse::read(
                    &mut payload,
                    &version,
                )?);
                Ok(None)
            }
            id if id == SConfigPong::to_id(version) => {
                let _pong = SConfigPong::read(&mut payload, &version)?;
                Ok(None)
            }
            id if id == SAcceptCodeOfConduct::to_id(version) => {
                let _accept = SAcceptCodeOfConduct::read(&mut payload, &version)?;
                Ok(None)
            }
            _ => Err(ReadingError::Message(format!(
                "Failed to handle packet id {} in Config State",
                packet.id
            ))),
        }
    }

    pub async fn handle_client_information_config(
        &mut self,
        client_information: SClientInformationConfig<'_>,
    ) {
        debug!("Handling client settings");
        if let (Ok(main_hand), Ok(chat_mode)) = (
            Hand::try_from(client_information.main_hand.0),
            ChatMode::try_from(client_information.chat_mode.0),
        ) {
            self.config = Some(PlayerConfig {
                locale: client_information.locale.to_string(),
                view_distance: NonZero::new(client_information.view_distance as u8)
                    .unwrap_or(NonZero::<u8>::MIN),
                chat_mode,
                chat_colors: client_information.chat_colors,
                skin_parts: client_information.skin_parts,
                main_hand,
                text_filtering: client_information.text_filtering,
                server_listing: client_information.server_listing,
            });
        } else {
            self.kick(TextComponent::text("Invalid hand or chat type"))
                .await;
        }
    }

    pub async fn handle_plugin_message(&mut self, plugin_message: SPluginMessage<'_>) {
        debug!("Handling plugin message");
        if self.meet_block_mod(&plugin_message).await {
            return;
        }
        if plugin_message.channel.starts_with(BRAND_CHANNEL_PREFIX) {
            debug!("Got a client brand");
            let mut brand_slice = plugin_message.data;
            match brand_slice.get_str_bounded_borrowed(256) {
                Ok(brand) => self.brand = Some(brand.to_string()),
                Err(e) => self.kick(TextComponent::text(e.to_string())).await,
            }
        }
    }

    pub async fn handle_resource_pack_response(
        &mut self,
        server: &Server,
        packet: SConfigResourcePack,
    ) {
        // Clients before 1.20.3 only get one pack and do not say which one they mean
        let Some(index) = self
            .awaited_resource_packs
            .iter()
            .position(|id| packet.uuid.is_nil() || *id == packet.uuid)
        else {
            return;
        };
        let result = packet.response_result();
        let loaded = matches!(result, ResourcePackResponseResult::DownloadSuccess);
        let failure = match result {
            // The client goes on with the pack and answers again
            ResourcePackResponseResult::Accepted | ResourcePackResponseResult::Downloaded => return,
            ResourcePackResponseResult::DownloadSuccess
            | ResourcePackResponseResult::Discarded
            | ResourcePackResponseResult::Unknown(_) => None,
            ResourcePackResponseResult::Declined => Some("Required resource pack was declined"),
            ResourcePackResponseResult::DownloadFail => Some("Failed to download resource pack"),
            ResourcePackResponseResult::InvalidUrl => Some("Invalid resource pack URL"),
            ResourcePackResponseResult::ReloadFailed => Some("Failed to reload resource pack"),
        };
        if let Some(reason) = failure
            && server.requires_resource_pack(self.awaited_resource_packs[index])
        {
            self.kick(TextComponent::text(reason)).await;
            return;
        }
        let id = self.awaited_resource_packs.swap_remove(index);
        if let Some(pack) = self.resource_packs.iter_mut().find(|pack| pack.id == id) {
            pack.loaded = loaded;
        }
        if self.awaited_resource_packs.is_empty() {
            self.start_known_packs(server).await;
        }
    }

    pub fn handle_config_cookie_response(&self, packet: &SConfigCookieResponse<'_>) {
        debug!(
            "Received cookie_response[config]: key: \"{}\", payload_length: \"{:?}\"",
            packet.key,
            packet.payload.as_ref().map(|p| p.len())
        );
    }
}
