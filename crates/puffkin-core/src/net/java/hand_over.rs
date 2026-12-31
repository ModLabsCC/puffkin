//! Moves a player's connection from one server process to the next during a hot restart.

use std::sync::PoisonError;

use serde::{Deserialize, Serialize};

use super::JavaClient;
use crate::entity::player::{ChatSession, MessageCache};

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

#[cfg(target_os = "linux")]
pub use linux::HandedConnection;

#[cfg(target_os = "linux")]
mod linux {
    use std::net::SocketAddr;
    use std::sync::{PoisonError, Weak, atomic::Ordering};

    use puffkin_data::packet::CURRENT_MC_VERSION;
    use puffkin_protocol::{
        ConnectionState,
        java::{
            client::play::CStartConfiguration, packet_decoder::DecoderState,
            packet_encoder::EncoderState, server::play::SConfigurationAcknowledged,
        },
        packet::MultiVersionJavaPacket,
    };
    use serde::{Deserialize, Serialize};
    use tokio::net::TcpStream;
    use uuid::Uuid;

    use crate::net::PacketRateLimiter;
    use crate::net::java::{
        JavaClient,
        client_packs::{ClientPack, PackOwner},
        pending::PendingConnection,
    };
    use crate::server::Server;

    /// A connection on its way to the next process.
    #[derive(Serialize, Deserialize)]
    pub struct HandedConnection {
        pub socket: i32,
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
    }

    impl JavaClient {
        /// Ends this client's tasks but keeps the connection open for the next process. What is
        /// already queued is still sent, everything later is dropped. `false` if the connection
        /// has ended or has no socket.
        pub fn detach(&self) -> bool {
            let mut held = self
                .tick_packets
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if self.socket.is_none() || self.is_closed() {
                return false;
            }
            self.drain_tick(&mut held);
            self.detached.store(true, Ordering::Release);
            self.close_token.cancel();
            true
        }

        /// The connection of a [detached](Self::detach) client whose tasks have ended. `None` if
        /// it broke meanwhile.
        pub fn take_connection(&self) -> Option<HandedConnection> {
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
            // Dropping the halves would shut the socket down.
            std::mem::forget((writer, reader));
            let client_packs = self.packs().clone();
            Some(HandedConnection {
                socket: self.socket?,
                address: self.address,
                server_address: self.server_address.clone(),
                server_port: self.server_port,
                resource_packs: client_packs.iter().map(|pack| pack.id).collect(),
                client_packs,
                brand: self.brand.load().as_ref().clone(),
                decoder,
                encoder,
            })
        }
    }

    impl PendingConnection {
        /// Continues a connection of the previous process. It is in the play phase.
        pub fn resume(
            connection: HandedConnection,
            stream: TcpStream,
            id: u64,
            packet_limiter: PacketRateLimiter,
            server: Weak<Server>,
        ) -> Result<Self, String> {
            let mut pending = Self::new(stream, connection.address, id, packet_limiter, server);
            pending
                .network_reader
                .restore(connection.decoder)
                .map_err(|err| err.to_string())?;
            pending
                .network_writer
                .restore(&connection.encoder)
                .map_err(|err| err.to_string())?;
            pending.server_address = connection.server_address;
            pending.server_port = connection.server_port;
            pending.resource_packs = if connection.client_packs.is_empty() {
                let ids = connection.resource_packs.into_iter();
                ids.map(ClientPack::unknown).collect()
            } else {
                connection.client_packs
            };
            pending.brand = connection.brand;
            pending.connection_state.store(ConnectionState::Play);
            Ok(pending)
        }

        /// Sends a player back to the configuration phase. The client drops its world and shows a
        /// loading screen, then joins like a new one.
        pub async fn reconfigure(&mut self, server: &Server) {
            self.send_packet_now(&CStartConfiguration).await;
            while let Some(packet) = self.get_packet().await {
                if packet.id == SConfigurationAcknowledged::to_id(CURRENT_MC_VERSION) {
                    self.login_success_sent = true;
                    self.connection_state.store(ConnectionState::Config);
                    // Plugins send theirs again
                    for pack in &mut self.resource_packs {
                        if pack.owner == PackOwner::Plugin {
                            pack.owner = PackOwner::PreviousServer;
                        }
                    }
                    self.handle_login_acknowledged(server).await;
                    return;
                }
            }
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use std::net::Ipv4Addr;
    use std::os::fd::{FromRawFd, OwnedFd};
    use std::sync::Weak;

    use bytes::Bytes;
    use puffkin_protocol::{
        ConnectionState,
        java::{packet_decoder::TCPNetworkDecoder, packet_encoder::TCPNetworkEncoder},
    };
    use tokio::net::{TcpListener, TcpStream};

    use super::HandedConnection;
    use crate::net::java::{JavaClient, client_packs::ClientPack, pending::PendingConnection};
    use crate::net::{GameProfile, PacketRateLimiter, PlayerConfig};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    const KEY: [u8; 16] = [3; 16];

    fn data(payload: &[u8]) -> Bytes {
        [&[0x2A], payload].concat().into()
    }

    /// The old process must not close the socket or add a packet after detaching, and the new
    /// one must continue both encrypted streams where they stopped.
    #[tokio::test]
    async fn a_detached_connection_continues_in_both_directions() -> TestResult {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let stream = TcpStream::connect(listener.local_addr()?).await?;
        let (accepted, address) = listener.accept().await?;
        let (from_server, to_server) = stream.into_split();
        let mut from_server = TCPNetworkDecoder::new(from_server);
        from_server.set_encryption(&KEY, &KEY)?;
        let mut to_server = TCPNetworkEncoder::new(to_server);
        to_server.set_encryption(&KEY, &KEY)?;

        let limiter = || PacketRateLimiter::new(false, 0.0, 0.0);
        let mut pending = PendingConnection::new(accepted, address, 0, limiter(), Weak::new());
        pending.network_reader.set_encryption(&KEY, &KEY)?;
        pending.network_writer.set_encryption(&KEY, &KEY)?;
        pending.connection_state.store(ConnectionState::Play);
        let packs = [ClientPack::unknown(uuid::Uuid::from_u128(1))];
        pending.resource_packs = packs.to_vec();
        to_server.write_packet(data(b"in 1")).await?;
        to_server.write_packet(data(b"in 2")).await?;
        to_server.flush().await?;
        let packet = pending.get_packet().await.ok_or("no packet")?;
        assert_eq!(&packet.payload[..], b"in 1");

        let profile = GameProfile {
            id: uuid::Uuid::nil(),
            name: "Steve".to_string(),
            properties: arc_swap::ArcSwap::default(),
            profile_actions: None,
        };
        let mut client = JavaClient::from_pending(pending, profile, PlayerConfig::default());
        client.start_outgoing_packet_task();
        client.try_enqueue_packet(data(b"out 1"));
        assert!(client.detach());
        client.try_enqueue_packet(data(b"too late"));
        client.await_tasks().await;
        let connection = client.take_connection().ok_or("no connection")?;
        drop(client);

        let connection: HandedConnection =
            serde_json::from_slice(&serde_json::to_vec(&connection)?)?;
        // SAFETY: `take_connection` left the socket open without an owner.
        let socket = unsafe { OwnedFd::from_raw_fd(connection.socket) };
        // This process's runtime already knows the old descriptor, unlike a new process's.
        let socket = socket.try_clone()?;
        let stream = TcpStream::from_std(std::net::TcpStream::from(socket))?;
        let mut resumed = PendingConnection::resume(connection, stream, 1, limiter(), Weak::new())?;
        assert_eq!(resumed.resource_packs, packs);
        to_server.write_packet(data(b"in 3")).await?;
        to_server.flush().await?;
        for payload in [b"in 2", b"in 3"] {
            let packet = resumed.get_packet().await.ok_or("no packet")?;
            assert_eq!(&packet.payload[..], payload);
        }
        resumed.network_writer.write_packet(data(b"out 2")).await?;
        resumed.network_writer.flush().await?;
        drop(resumed);
        for payload in [b"out 1", b"out 2"] {
            let packet = from_server.get_raw_packet().await?;
            assert_eq!(&packet.payload[..], payload);
        }
        assert!(from_server.get_raw_packet().await.is_err());
        Ok(())
    }
}
