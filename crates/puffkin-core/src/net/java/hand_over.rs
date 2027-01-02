//! Moves a player's connection from one server to another: to the next process during a hot
//! restart, or to another server of the network with a seamless transfer.

use std::net::SocketAddr;
use std::sync::{MutexGuard, PoisonError, atomic::Ordering};
use std::time::Duration;

use puffkin_data::{dimension::Dimension, packet::CURRENT_MC_VERSION};
use puffkin_protocol::{
    ConnectionState,
    java::{
        client::play::{CCustomPayload, CPlayServerLinks, CStartConfiguration},
        packet_decoder::DecoderState,
        packet_encoder::EncoderState,
        server::play::{
            SChatAck, SChatCommand, SChatCommandSigned, SChatMessage, SChunkBatch,
            SClientInformationPlay, SConfigurationAcknowledged, SConfirmTeleport, SCookieResponse,
            SCustomPayload, SPlayPingRequest, SPlayPong, SPlayResourcePack, SPlayerCommand,
            SPlayerInput, SPlayerLoaded, SPlayerSession, SSetHeldItem,
        },
    },
    packet::MultiVersionJavaPacket,
};
use puffkin_util::version::JavaMinecraftVersion;
use serde::{Deserialize, Serialize};
use tokio::time::timeout;
use tracing::info;
use uuid::Uuid;

use super::{
    JavaClient, JavaReadHalf, JavaWriteHalf,
    block_mod::Described,
    client_packs::{ClientPack, PackChanges, PackOwner},
    login::login_acknowledged::server_links,
    pending::PendingConnection,
    raw_packets::RawTraces,
};
use crate::entity::{
    KeptId,
    player::{ChatSession, MessageCache, Player, TransferWay},
};
use crate::net::{GameProfile, PacketHandlerResult, PlayerConfig};
use crate::server::Server;
use crate::world::World;

/// How much a client may send until it has noticed that its connection moves.
const MAX_UNREAD_BYTES: u64 = 1024 * 1024;
/// How long a client may take to go to the configuration phase.
const CONFIGURATION_LIMIT: Duration = Duration::from_secs(20);

/// What a client still shows and expects from the process or server it was handed over by. With
/// it the player stays in the game; without it they go through the configuration phase again.
#[derive(Serialize, Deserialize)]
pub struct PlaySession {
    pub entity_id: i32,
    /// Encoded packets that remove what only the old process knew, such as entities, tab list
    /// entries, scoreboards and boss bars.
    pub cleanup: Vec<Vec<u8>>,
    pub chunks: Vec<(i32, i32)>,
    /// Received packets that no tick has handled yet.
    pub inbound: Vec<(i32, Vec<u8>)>,
    pub last_teleport_id: i32,
    pub awaiting_teleport: Option<(i32, [f64; 3])>,
    pub input: i8,
    pub sprinting: bool,
    pub chat_session: ChatSession,
    pub message_cache: MessageCache,
    pub voice_chat: bool,
    /// Set for a player who comes from another server.
    #[serde(default)]
    pub shown_world: Option<ShownWorld>,
    /// The dimension of that world, if this server has it too.
    #[serde(skip)]
    pub shown_dimension: Option<Dimension>,
    /// Whether the client has other tags than this server.
    #[serde(skip)]
    pub wants_tags: bool,
    /// Whether the client has to load a new world, because this server's does not fit into the
    /// one that it shows.
    #[serde(skip)]
    pub starts_over: bool,
}

/// What a client cannot learn about its world without loading a new one.
#[derive(Serialize, Deserialize, PartialEq, Eq)]
pub struct ShownWorld {
    name: String,
    dimension: String,
    flat: bool,
    sea_level: i32,
    hardcore: bool,
    online_mode: bool,
}

impl ShownWorld {
    pub(crate) fn of(server: &Server, world: &World) -> Self {
        Self {
            name: world.world_key().to_owned(),
            dimension: world.dimension.minecraft_name.to_owned(),
            flat: world.is_flat(),
            sea_level: world.sea_level,
            hardcore: server.basic_config.hardcore,
            online_mode: server.advanced_config.networking.java.online_mode,
        }
    }
}

/// How a player gets here from another server, until they have confirmed their first position.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Arriving {
    /// The client keeps its world.
    InWorld,
    /// The client gets a new world. Then it also starts a new chat session.
    Anew,
}

impl JavaClient {
    /// Decides whether a player from another server can keep the world that the client shows.
    pub(crate) fn enter(&self, server: &Server, world: &World) {
        let mut resumed = self.resumed.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(session) = resumed.as_mut() else {
            return;
        };
        let mut kept_id = KeptId::claim(session.entity_id, server);
        if let Some(shown) = &session.shown_world {
            let stays = kept_id.is_some() && *shown == ShownWorld::of(server, world);
            session.starts_over = !stays;
            if !stays {
                kept_id = None;
            }
            if let Some(arrival) = &mut *self.arrival.lock().unwrap_or_else(PoisonError::into_inner)
            {
                arrival.way = if stays {
                    TransferWay::SameWorld
                } else {
                    TransferWay::NewWorld
                };
            }
            self.arriving.store(Some(if stays {
                Arriving::InWorld
            } else {
                Arriving::Anew
            }));
        }
        *self.kept_id.lock().unwrap_or_else(PoisonError::into_inner) = kept_id;
    }

    /// Whether this server knows what the client shows. Without it, only the configuration phase
    /// can clean that up.
    pub(crate) fn can_stay_in_game(&self) -> bool {
        // If a plugin translates, raw packets are in a format that can't be read
        !self.translated_by_plugin && !self.raw_traces().unknown
    }

    /// The own entity ID and the dimension of a client that already shows a world.
    pub(super) fn shown_world(&self) -> Option<(i32, Dimension)> {
        let resumed = self.resumed.lock().unwrap_or_else(PoisonError::into_inner);
        let session = resumed.as_ref()?;
        Some((session.entity_id, session.shown_dimension.clone()?))
    }

    pub(crate) fn raw_traces(&self) -> MutexGuard<'_, RawTraces> {
        (self.raw_traces.lock()).unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether a packet was meant for the server that the player comes from.
    pub(super) fn is_late(&self, packet_id: i32) -> bool {
        let Some(arriving) = self.arriving.load() else {
            return false;
        };
        let version = CURRENT_MC_VERSION;
        // The same on every server
        let is_about_client = [
            SConfirmTeleport::to_id(version),
            SPlayerLoaded::to_id(version),
            SChunkBatch::to_id(version),
            SClientInformationPlay::to_id(version),
            SCustomPayload::to_id(version),
            SPlayerSession::to_id(version),
            SPlayResourcePack::to_id(version),
            SCookieResponse::to_id(version),
            SPlayPingRequest::to_id(version),
            SPlayPong::to_id(version),
        ]
        .contains(&packet_id);
        let continues = [
            SPlayerInput::to_id(version),
            SPlayerCommand::to_id(version),
            SSetHeldItem::to_id(version),
            SChatAck::to_id(version),
            SChatMessage::to_id(version),
            SChatCommand::to_id(version),
            SChatCommandSigned::to_id(version),
        ]
        .contains(&packet_id);
        !(is_about_client || continues && arriving == Arriving::InWorld)
    }

    /// The name and the links of this server, which clients normally get before they join.
    pub(crate) fn send_server_identity(&self, server: &Server) {
        let brand = server.get_branding();
        self.try_send_packet(&CCustomPayload::new(brand.channel, brand.data));
        self.try_send_packet(&CPlayServerLinks::new(&server_links(server)));
    }

    /// The client has confirmed its first position on this server.
    pub(super) fn finish_arrival(&self, player: &Player) {
        // Without a new world, clients do not say that they have loaded it
        if self.arriving.take() == Some(Arriving::InWorld) {
            player.set_client_loaded(true);
        }
    }

    /// Whether the previous process handed this client over and its player has not joined yet.
    pub(crate) fn is_resumed(&self) -> bool {
        self.resumed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
    }

    /// The entity ID and chat state that the player of this client had before a hot restart.
    pub(crate) fn take_resumed_identity(&self) -> Option<(i32, ChatSession, MessageCache)> {
        let mut resumed = self.resumed.lock().unwrap_or_else(PoisonError::into_inner);
        let session = resumed.as_mut().filter(|session| !session.starts_over)?;
        Some((
            session.entity_id,
            std::mem::take(&mut session.chat_session),
            std::mem::take(&mut session.message_cache),
        ))
    }
}

/// What another server needs to continue a connection, except for the connection itself.
#[derive(Clone, Serialize, Deserialize)]
pub struct HandedConnection {
    address: SocketAddr,
    server_address: String,
    server_port: u16,
    /// Only the IDs, from processes before `client_packs`.
    #[serde(default)]
    resource_packs: Vec<Uuid>,
    #[serde(default)]
    client_packs: Vec<ClientPack>,
    brand: Option<String>,
    #[serde(default)]
    has_block_mod: bool,
    decoder: DecoderState,
    encoder: EncoderState,
    /// The protocol version of the client.
    #[serde(default = "current_protocol")]
    protocol: i32,
    #[serde(default)]
    relay: Option<String>,
}

const fn current_protocol() -> i32 {
    CURRENT_MC_VERSION.protocol_version()
}

impl HandedConnection {
    pub(crate) const fn address(&self) -> SocketAddr {
        self.address
    }

    /// With the address at which the client would have reached the next server itself.
    pub(super) fn arriving_at(mut self, host: &str, port: u16) -> Self {
        host.clone_into(&mut self.server_address);
        self.server_port = port;
        self
    }
}

impl JavaClient {
    /// [`Self::detach_with`] nothing to describe. `false` if the connection has ended.
    #[cfg(any(test, target_os = "linux"))]
    pub(crate) fn detach(&self) -> bool {
        self.detach_with(|| ()).is_some()
    }

    /// Ends this client's tasks but keeps the connection open for whoever continues it. What is
    /// already queued is still sent, everything later is dropped. Returns what `describe` says after
    /// the last packet is queued and before the player is removed, or `None` if the connection has
    /// ended.
    pub(crate) fn detach_with<T>(&self, describe: impl FnOnce() -> T) -> Option<T> {
        let mut held = self
            .tick_packets
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if self.is_closed() {
            return None;
        }
        self.drain_tick(&mut held);
        self.detached.store(true, Ordering::Release);
        drop(held);
        let description = describe();
        self.close_token.cancel();
        Some(description)
    }

    /// The connection of a [detached](Self::detach_with) client whose tasks have ended. `None` if it
    /// broke meanwhile.
    pub(crate) fn take_connection(
        &self,
    ) -> Option<(JavaReadHalf, JavaWriteHalf, HandedConnection)> {
        let writer = self
            .network_writer
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()?;
        let reader = self
            .network_reader
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()?;
        let (writer, encoder) = writer.into_parts();
        let (reader, decoder) = reader.into_parts()?;
        let client_packs = self.packs().clone();
        // The next server claims it, or this one if the player comes back
        self.kept_id
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        let connection = HandedConnection {
            address: self.address,
            server_address: self.server_address.clone(),
            server_port: self.server_port,
            resource_packs: client_packs.iter().map(|pack| pack.id).collect(),
            client_packs,
            brand: self.brand.load().as_ref().clone(),
            has_block_mod: self.has_block_mod(),
            decoder,
            encoder,
            protocol: self.version.load().protocol_version(),
            relay: self.relay.clone(),
        };
        // The writer's task has flushed it
        Some((reader, writer.into_inner(), connection))
    }
}

impl PendingConnection {
    /// The reverse of [`Self::restore`]. Reads until the client's side ends first.
    pub(super) async fn into_handed(mut self) -> Result<HandedConnection, String> {
        self.network_reader
            .read_until_closed(MAX_UNREAD_BYTES)
            .await
            .map_err(|err| err.to_string())?;
        let (_, encoder) = self.network_writer.into_parts();
        let (_, decoder) = self
            .network_reader
            .into_parts()
            .ok_or("The connection has no reader")?;
        Ok(HandedConnection {
            address: self.address,
            server_address: self.server_address,
            server_port: self.server_port,
            resource_packs: Vec::new(),
            client_packs: self.resource_packs,
            brand: self.brand,
            has_block_mod: self.block_mod.is_some(),
            decoder,
            encoder,
            protocol: self.version.load().protocol_version(),
            relay: self.relay,
        })
    }

    /// Lets this connection continue where another one stopped.
    pub(crate) fn restore(
        &mut self,
        connection: HandedConnection,
        server: &Server,
    ) -> Result<(), String> {
        self.network_reader
            .restore(connection.decoder)
            .map_err(|err| err.to_string())?;
        self.network_writer
            .restore(&connection.encoder)
            .map_err(|err| err.to_string())?;
        self.address = connection.address;
        self.server_address = connection.server_address;
        self.server_port = connection.server_port;
        self.resource_packs = if connection.client_packs.is_empty() {
            let ids = connection.resource_packs.into_iter();
            ids.map(ClientPack::unknown).collect()
        } else {
            connection.client_packs
        };
        self.brand = connection.brand;
        self.block_mod = connection.has_block_mod.then(Described::default);
        self.set_version(
            JavaMinecraftVersion::from_protocol(connection.protocol as u32),
            server,
        );
        // Whoever passes on this connection has said so already
        self.relay = self.relay.take().or(connection.relay);
        Ok(())
    }

    /// Sends a player back to the configuration phase, for which the client drops its world and
    /// shows a loading screen. `false` if the connection ended.
    pub(super) async fn start_configuration(&mut self) -> bool {
        self.connection_state.store(ConnectionState::Play);
        self.send_packet_now(&CStartConfiguration).await;
        while let Some(packet) = self.get_packet().await {
            let Some(packet) = self.translate_incoming(&packet).await else {
                continue;
            };
            if packet.id == SConfigurationAcknowledged::to_id(CURRENT_MC_VERSION) {
                self.connection_state.store(ConnectionState::Config);
                self.disown_plugin_packs();
                return true;
            }
        }
        false
    }

    /// Plugins send their packs again if they still want them.
    fn disown_plugin_packs(&mut self) {
        for pack in &mut self.resource_packs {
            if pack.owner == PackOwner::Plugin {
                pack.owner = PackOwner::PreviousServer;
            }
        }
    }

    /// Continues with a client in the game: with its session if there is one and the packs stay
    /// the same, or else with the configuration phase.
    pub(crate) async fn continue_play(
        &mut self,
        server: &Server,
        profile: GameProfile,
        config: PlayerConfig,
        session: Option<Box<PlaySession>>,
    ) -> Option<PacketHandlerResult> {
        self.connection_state.store(ConnectionState::Play);
        if let Some(mut session) = session {
            let is_elsewhere = session.shown_world.is_some();
            session.shown_dimension = session.shown_world.as_ref().and_then(|shown| {
                let worlds = server.worlds.load();
                let mut dimensions = worlds.iter().map(|world| &world.dimension);
                dimensions
                    .find(|dimension| dimension.minecraft_name == shown.dimension)
                    .cloned()
            });
            let kept = kept_packs(
                server,
                self.version.load(),
                &self.server_address,
                self.server_port,
                &self.resource_packs,
                is_elsewhere,
            );
            if let Some(packs) = kept.await {
                self.resource_packs = packs;
                if is_elsewhere {
                    self.disown_plugin_packs();
                }
                self.resumed = Some(session);
                return Some(PacketHandlerResult::ReadyToPlay(profile, config));
            }
            info!(
                "The resource packs changed; {} loads the world again",
                profile.name
            );
        }
        self.gameprofile = Some(profile);
        self.config = Some(config);
        if !timeout(CONFIGURATION_LIMIT, self.start_configuration())
            .await
            .unwrap_or(false)
        {
            return Some(PacketHandlerResult::Stop);
        }
        self.configure_again(server).await
    }

    /// Lets a client in the configuration phase join like a new one.
    async fn configure_again(&mut self, server: &Server) -> Option<PacketHandlerResult> {
        self.connection_state.store(ConnectionState::Config);
        self.login_success_sent = true;
        self.handle_login_acknowledged(server).await
    }
}

/// The packs of a client if it has all of this server and no others, or else `None`. Another server
/// can have another pack with the same ID.
pub(super) async fn kept_packs(
    server: &Server,
    version: JavaMinecraftVersion,
    host: &str,
    port: u16,
    packs: &[ClientPack],
    is_elsewhere: bool,
) -> Option<Vec<ClientPack>> {
    let offered = server.java_resource_packs(version, host, port).await;
    let mut packs = packs.to_vec();
    let PackChanges { push, pop } =
        PackChanges::apply(&mut packs, &offered.packs, |pack, offered| {
            if is_elsewhere {
                pack.has_loaded(&offered.sha1)
            } else {
                pack.was_sent(offered)
            }
        });
    (push.is_empty() && pop.is_empty()).then_some(packs)
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;
    use std::sync::Arc;

    use bytes::Bytes;
    use puffkin_protocol::java::{
        packet_decoder::TCPNetworkDecoder, packet_encoder::TCPNetworkEncoder,
    };
    use tokio::io::{AsyncWriteExt, BufReader, DuplexStream, ReadHalf, WriteHalf};

    use super::*;
    use crate::entity::Entity;
    use crate::net::java::login::tests::encrypting_server;
    use crate::net::{GameProfile, PacketRateLimiter, PlayerConfig};

    type TestResult = Result<(), Box<dyn std::error::Error>>;
    type FromServer = TCPNetworkDecoder<BufReader<ReadHalf<DuplexStream>>>;
    type ToServer = TCPNetworkEncoder<WriteHalf<DuplexStream>>;

    const KEY: [u8; 16] = [3; 16];

    fn data(payload: &[u8]) -> Bytes {
        [&[0x2A], payload].concat().into()
    }

    /// A connection to `server` in the play phase, and what its client receives and sends.
    fn connection(server: &Arc<Server>) -> (PendingConnection, FromServer, ToServer) {
        let (transport, client) = tokio::io::duplex(1 << 16);
        let (read, write) = tokio::io::split(transport);
        let connection = pending(server, Box::new(read), Box::new(write));
        let (read, write) = tokio::io::split(client);
        (
            connection,
            TCPNetworkDecoder::new(BufReader::new(read)),
            TCPNetworkEncoder::new(write),
        )
    }

    fn pending(
        server: &Arc<Server>,
        read: JavaReadHalf,
        write: JavaWriteHalf,
    ) -> PendingConnection {
        let pending = PendingConnection::from_transport(
            read,
            write,
            (Ipv4Addr::LOCALHOST, 0).into(),
            0,
            PacketRateLimiter::new(false, 0.0, 0.0),
            Arc::downgrade(server),
        );
        pending.connection_state.store(ConnectionState::Play);
        pending
    }

    async fn receive(pending: &mut PendingConnection, payloads: &[&[u8]]) -> TestResult {
        for payload in payloads {
            let packet = pending.get_packet().await.ok_or("no packet")?;
            assert_eq!(&packet.payload[..], *payload);
        }
        Ok(())
    }

    /// The first server must not add a packet after detaching, and the next ones must continue
    /// both encrypted streams where they stopped, over the same connection or another one.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_detached_connection_continues_in_both_directions() -> TestResult {
        let folder = tempfile::tempdir()?;
        let server = encrypting_server(&folder).await?;
        let (mut first, mut from_server, mut to_server) = connection(&server);
        first.network_reader.set_encryption(&KEY, &KEY)?;
        first.network_writer.set_encryption(&KEY, &KEY)?;
        from_server.set_encryption(&KEY, &KEY)?;
        to_server.set_encryption(&KEY, &KEY)?;
        let packs = [ClientPack::unknown(Uuid::from_u128(1))];
        first.resource_packs = packs.to_vec();
        first.block_mod = Some(Described::default());
        to_server.write_packet(data(b"in 1")).await?;
        to_server.write_packet(data(b"in 2")).await?;
        receive(&mut first, &[b"in 1"]).await?;

        let profile = GameProfile {
            id: Uuid::nil(),
            name: "Steve".to_string(),
            properties: arc_swap::ArcSwap::default(),
            profile_actions: None,
        };
        let mut client = JavaClient::from_pending(first, profile, PlayerConfig::default());
        client.start_outgoing_packet_task();
        client.try_enqueue_packet(data(b"out 1"));
        assert!(client.detach());
        client.try_enqueue_packet(data(b"too late"));
        client.await_tasks().await;
        let (read, write, handed) = client.take_connection().ok_or("no connection")?;
        drop(client);

        let mut second = pending(&server, read, write);
        second.restore(handed, &server)?;
        assert_eq!(second.resource_packs, packs);
        assert!(second.block_mod.is_some());
        to_server.write_packet(data(b"in 3")).await?;
        receive(&mut second, &[b"in 2", b"in 3"]).await?;
        second.network_writer.write_packet(data(b"out 2")).await?;
        second.network_writer.flush().await?;
        to_server.write_packet(data(b"in 4")).await?;

        // What is in front of the servers ends this connection and continues it elsewhere
        let (mut write, encoder) = to_server.into_parts();
        write.shutdown().await?;
        let handed = second.into_handed().await?;
        for payload in [b"out 1", b"out 2"] {
            assert_eq!(&from_server.get_raw_packet().await?.payload[..], payload);
        }
        let (_, decoder) = from_server.into_parts().ok_or("no reader")?;
        assert!(decoder.unread.is_empty());

        let (mut third, mut from_server, mut to_server) = connection(&server);
        third.restore(
            serde_json::from_slice(&serde_json::to_vec(&handed)?)?,
            &server,
        )?;
        assert!(third.block_mod.is_some());
        from_server.restore(decoder)?;
        to_server.restore(&encoder)?;
        to_server.write_packet(data(b"in 5")).await?;
        receive(&mut third, &[b"in 4", b"in 5"]).await?;
        third.network_writer.write_packet(data(b"out 3")).await?;
        third.network_writer.flush().await?;
        let packet = from_server.get_raw_packet().await?;
        assert_eq!(&packet.payload[..], b"out 3");
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn nobody_else_gets_the_id_of_a_player_from_another_server() -> TestResult {
        const COUNT: i32 = 100;

        let folder = tempfile::tempdir()?;
        let server = encrypting_server(&folder).await?;
        let id = Entity::reserve_ids(1) + COUNT / 2;
        let kept = KeptId::claim(id, &server).ok_or("the ID is taken")?;
        assert!(KeptId::claim(id, &server).is_none());
        let first = Entity::reserve_ids(COUNT);
        assert!(!(first..first + COUNT).contains(&id));
        drop(kept);
        assert!(KeptId::claim(id, &server).is_some());
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn older_clients_go_back_to_the_configuration_phase() -> TestResult {
        const START_CONFIGURATION_1_20_2: i32 = 0x65;
        const CONFIGURATION_ACKNOWLEDGED_1_20_2: u8 = 0x0B;

        let folder = tempfile::tempdir()?;
        let server = encrypting_server(&folder).await?;
        let (mut pending, mut from_server, mut to_server) = connection(&server);
        pending.set_version(JavaMinecraftVersion::V_1_20_2, &server);

        // A client still sends packets of the game until it has read the request
        to_server.write_packet(data(b"late")).await?;
        to_server
            .write_packet(vec![CONFIGURATION_ACKNOWLEDGED_1_20_2].into())
            .await?;
        assert!(pending.start_configuration().await);
        assert_eq!(pending.connection_state.load(), ConnectionState::Config);
        assert_eq!(
            from_server.get_raw_packet().await?.id,
            START_CONFIGURATION_1_20_2
        );
        Ok(())
    }
}
