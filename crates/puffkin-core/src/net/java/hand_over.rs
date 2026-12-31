//! Moves a player's connection from one server to another: to the next process during a hot
//! restart, or to another server of the network with a seamless transfer.

use std::net::SocketAddr;
use std::sync::{PoisonError, atomic::Ordering};

use puffkin_data::packet::CURRENT_MC_VERSION;
use puffkin_protocol::{
    ConnectionState,
    java::{
        client::play::CStartConfiguration, packet_decoder::DecoderState,
        packet_encoder::EncoderState, server::play::SConfigurationAcknowledged,
    },
    packet::MultiVersionJavaPacket,
};
use puffkin_util::version::JavaMinecraftVersion;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{
    JavaClient, JavaReadHalf, JavaWriteHalf,
    client_packs::{ClientPack, PackOwner},
    pending::PendingConnection,
};
use crate::entity::player::{ChatSession, MessageCache};
use crate::net::PacketHandlerResult;
use crate::server::Server;

/// How much a client may send until it has noticed that its connection moves.
const MAX_UNREAD_BYTES: u64 = 1024 * 1024;

/// What a client still shows and expects from the process it was handed over by. With it the
/// player stays in the world; without it they go through the configuration phase again.
#[derive(Serialize, Deserialize)]
pub struct PlaySession {
    pub entity_id: i32,
    /// Encoded packets that remove what only the old process knew: entities, tab list entries,
    /// scoreboards and boss bars.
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
}

impl JavaClient {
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
        let session = resumed.as_mut()?;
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
    #[cfg(target_os = "linux")]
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
    /// Ends this client's tasks but keeps the connection open for whoever continues it. What is
    /// already queued is still sent, everything later is dropped. `false` if the connection has
    /// ended.
    pub(crate) fn detach(&self) -> bool {
        let mut held = self
            .tick_packets
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if self.is_closed() {
            return false;
        }
        self.drain_tick(&mut held);
        self.detached.store(true, Ordering::Release);
        self.close_token.cancel();
        true
    }

    /// The connection of a [detached](Self::detach) client whose tasks have ended. `None` if it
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
        let connection = HandedConnection {
            address: self.address,
            server_address: self.server_address.clone(),
            server_port: self.server_port,
            resource_packs: client_packs.iter().map(|pack| pack.id).collect(),
            client_packs,
            brand: self.brand.load().as_ref().clone(),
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
    pub(crate) async fn start_configuration(&mut self) -> bool {
        self.connection_state.store(ConnectionState::Play);
        self.send_packet_now(&CStartConfiguration).await;
        while let Some(packet) = self.get_packet().await {
            let Some(packet) = self.translate_incoming(&packet).await else {
                continue;
            };
            if packet.id == SConfigurationAcknowledged::to_id(CURRENT_MC_VERSION) {
                self.connection_state.store(ConnectionState::Config);
                // Plugins send theirs again if they still want them
                for pack in &mut self.resource_packs {
                    if pack.owner == PackOwner::Plugin {
                        pack.owner = PackOwner::PreviousServer;
                    }
                }
                return true;
            }
        }
        false
    }

    /// Lets a client in the configuration phase join like a new one.
    pub(crate) async fn configure_again(&mut self, server: &Server) -> Option<PacketHandlerResult> {
        self.connection_state.store(ConnectionState::Config);
        self.login_success_sent = true;
        self.handle_login_acknowledged(server).await
    }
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
