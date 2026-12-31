//! Sends players to another server of the network over the connection they already have.
//!
//! 1. The old server connects to the Java port of the new one, says that it knows the secret of
//!    the network, and asks whether the player may come. They keep playing until the answer.
//! 2. The player leaves the old server like everybody else, but the connection stays open.
//! 3. The old server asks the [`relay`] to lead the connection to the new server, and tells the
//!    new one how to go on with it.
//! 4. The connection arrives with a token. The player joins like a new one, without a login. The
//!    client keeps its world, gets a new one or goes to the configuration phase, whichever is the
//!    first that is possible (see [`PlaySession`]).
//!
//! If the connection cannot get to the new server, it comes back with the same token, and the
//! player joins the old server again.

use std::net::SocketAddr;
use std::num::NonZero;
use std::sync::{Arc, PoisonError};
use std::time::Duration;

use puffkin_config::SeamlessTransferConfig;
use puffkin_data::{packet::CURRENT_MC_VERSION, translation};
use puffkin_protocol::{
    ConnectionState, Property,
    codec::var_int::VarInt,
    java::{
        client::play::{CStoreCookie, CTransfer},
        packet_encoder::TCPNetworkEncoder,
        server::handshake::SHandShake,
    },
};
use puffkin_util::{text::TextComponent, version::JavaMinecraftVersion};
use serde::{Deserialize, Serialize};
use tokio::{
    net::{
        TcpStream,
        tcp::{OwnedReadHalf, OwnedWriteHalf},
    },
    time::timeout,
};
use tracing::{debug, info, warn};
use uuid::Uuid;

use super::{
    JavaClient,
    client_configuration::Fingerprint,
    client_packs::{PACK_COOKIE, write_pack_cookie},
    hand_over::{HandedConnection, PlaySession},
    handshake::refuses_protocol,
    login::pre_login,
    pending::PendingConnection,
};
use crate::{
    entity::player::Player,
    net::{GameProfile, PacketHandlerResult, PacketRateLimiter, PlayerConfig, can_not_join},
    server::{ReservedSession, Server},
};

mod arrivals;
mod channel;
mod prepared_chunks;
mod relay;

pub use arrivals::Arrivals;
use arrivals::{ARRIVAL_LIMIT, Arrival, Token};
use channel::{Channel, ChannelError};
pub use prepared_chunks::PreparedChunks;

/// Follows the host in the handshake of a connection that is not from a client. The number changes
/// whenever a message below does, or a type in it: servers with another one use the transfer
/// packet. New fields with a default are fine. Behind it is the token of a player, or nothing if
/// a server wants to talk.
const MARKER: &str = "\0puffkin-transfer-2\0";

const CONNECT_LIMIT: Duration = Duration::from_secs(3);
/// How long the new server may take to decide, which can include a plugin that loads the player.
const ANSWER_LIMIT: Duration = Duration::from_secs(5);
/// How long the new server keeps a place for a player who may come.
const OFFER_LIMIT: Duration = Duration::from_secs(30);

/// What the old server says first.
#[derive(Serialize, Deserialize)]
struct Offer {
    id: Uuid,
    name: String,
    properties: Vec<Property>,
    /// Whether somebody has checked that they are who they say.
    authenticated: bool,
    address: SocketAddr,
    protocol: i32,
    view_distance: NonZero<u8>,
}

#[derive(Serialize, Deserialize)]
enum Answer {
    Welcome { token: Token },
    Refused { reason: TextComponent },
}

/// What the old server says once the player has left it.
#[derive(Serialize, Deserialize)]
struct HandOver {
    config: PlayerConfig,
    connection: HandedConnection,
    /// What the client learned in the configuration phase.
    configuration: Fingerprint,
    play: Option<Box<PlaySession>>,
}

/// The new server has everything.
#[derive(Serialize, Deserialize)]
struct Received;

/// The player is back on the old server.
#[derive(Serialize, Deserialize)]
struct CameBack;

/// Why a player did not leave.
pub enum NotSent {
    /// The transfer packet may still work.
    Impossible(String),
    /// The new server does not want them, or not now.
    Refused(TextComponent),
}

/// A player whom the new server waits for.
pub struct Departure {
    channel: Channel<OwnedReadHalf, OwnedWriteHalf>,
    token: Token,
    host: String,
    port: u16,
    configuration: Fingerprint,
    /// Set in the tick in which the player leaves.
    play: Option<Box<PlaySession>>,
}

fn config(server: &Server) -> Option<&SeamlessTransferConfig> {
    let config = &server.advanced_config.networking.java.seamless_transfer;
    config.enabled.then_some(config)
}

pub fn is_enabled(server: &Server) -> bool {
    config(server).is_some()
}

/// The first bytes of a connection to another server, as a normal handshake, so that a server
/// without seamless transfers knows what to do with it.
async fn first_packet(host: &str, port: u16, token: &str) -> Vec<u8> {
    let handshake = SHandShake {
        protocol_version: VarInt(CURRENT_MC_VERSION.protocol_version()),
        server_address: format!("{host}{MARKER}{token}").into(),
        server_port: port,
        next_state: ConnectionState::Login,
    };
    let mut bytes = Vec::new();
    if let Ok(packet) = JavaClient::encode_packet(&handshake) {
        let _ = TCPNetworkEncoder::new(&mut bytes)
            .write_packet(packet)
            .await;
    }
    bytes
}

/// Whether this player's connection can go to another server.
pub fn is_possible(server: &Server, client: &JavaClient) -> bool {
    config(server).is_some()
        && client.relay.is_some()
        // Older clients have no configuration phase
        && client.version.load() >= JavaMinecraftVersion::V_1_20_2
        // Players who leave because the server stops have no time to wait
        && !server.stop_token.is_cancelled()
}

/// Sends a player to another server. They keep playing until that one agrees.
pub async fn send(
    server: &Arc<Server>,
    player: &Player,
    client: &JavaClient,
    host: &str,
    port: u16,
) -> Result<(), NotSent> {
    let impossible = |reason: &dyn ToString| NotSent::Impossible(reason.to_string());
    let config = config(server).ok_or_else(|| impossible(&"It is not enabled"))?;
    let departure = tokio::select! {
        departure = ask(server, config, player, client, host, port) => departure?,
        () = server.stop_token.cancelled() => return Err(impossible(&"The server stops")),
        () = client.await_close_interrupt() => return Err(impossible(&"The player left")),
    };
    client.leave_with(departure);
    tokio::select! {
        // `leave` does it in the next tick
        () = client.await_close_interrupt() => {}
        () = server.stop_token.cancelled() => {}
    }
    if client.is_detached() {
        Ok(())
    } else {
        client.take_departure();
        Err(impossible(&"The player left"))
    }
}

/// Lets a player go whom another server waits for. In the tick, because nothing may change what
/// their client shows between the description of it and the end.
pub fn leave(server: &Server, player: &Player, client: &JavaClient) {
    let mut departure = client
        .departure
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let Some(departure) = departure.as_mut() else {
        return;
    };
    if client.is_closed() {
        return;
    }
    if client.version.load() == CURRENT_MC_VERSION {
        departure.play = player.leave_play_session(server, true).map(Box::new);
    }
    client.detach();
    // Chunks were still sent until now
    if let Some(play) = &mut departure.play {
        play.chunks = player.sent_chunks();
    }
}

async fn ask(
    server: &Server,
    config: &SeamlessTransferConfig,
    player: &Player,
    client: &JavaClient,
    host: &str,
    port: u16,
) -> Result<Departure, NotSent> {
    let connect = async {
        let stream = TcpStream::connect((host, port)).await?;
        stream.set_nodelay(true)?;
        let (reader, mut writer) = stream.into_split();
        let start = first_packet(host, port, "").await;
        tokio::io::AsyncWriteExt::write_all(&mut writer, &start).await?;
        Channel::connect(reader, writer, &config.secret).await
    };
    let mut channel = timeout(CONNECT_LIMIT, connect)
        .await
        .map_err(|_| NotSent::Impossible("There is no answer".to_owned()))?
        .map_err(|err: ChannelError| NotSent::Impossible(err.to_string()))?;

    let java = &server.advanced_config.networking.java;
    let proxy = &server.advanced_config.networking.proxy;
    let offer = Offer {
        id: player.gameprofile.id,
        name: player.gameprofile.name.clone(),
        properties: player.gameprofile.properties.load().to_vec(),
        authenticated: java.online_mode
            || (proxy.enabled
                && (proxy.velocity.enabled || proxy.vine.enabled || proxy.bungeecord.enabled)),
        address: client.address,
        protocol: client.version.load().protocol_version(),
        view_distance: player.config.load().view_distance,
    };
    let answer = timeout(ANSWER_LIMIT, async {
        channel.send(&offer).await?;
        channel.receive().await
    });
    let refused = |reason: String| NotSent::Refused(TextComponent::text(reason));
    match answer.await {
        Ok(Ok(Answer::Welcome { token })) => Ok(Departure {
            channel,
            token,
            host: host.to_owned(),
            port,
            configuration: Fingerprint::of(server),
            play: None,
        }),
        Ok(Ok(Answer::Refused { reason })) => Err(NotSent::Refused(reason)),
        Ok(Err(err)) => Err(refused(format!("The other server did not answer: {err}"))),
        Err(_) => Err(refused("The other server took too long".to_owned())),
    }
}

impl Departure {
    /// Hands over the connection of a player who has left this server.
    pub async fn finish(mut self, server: &Arc<Server>, player: &Player, client: &JavaClient) {
        let name = &client.gameprofile.name;
        let Some((reader, writer, connection)) = client.take_connection() else {
            debug!("{name} disconnected on the way to another server");
            return;
        };
        let mut pending = PendingConnection::from_transport(
            reader,
            writer,
            client.address,
            client.id,
            PacketRateLimiter::from_config(&server.advanced_config.networking.java.packet_limiter),
            Arc::downgrade(server),
        );
        if let Err(err) = pending.restore(connection, server) {
            warn!("Failed to continue the connection of {name}: {err}");
            return;
        }
        pending.connection_state.store(ConnectionState::Play);
        if let Some(play) = &mut self.play {
            player.finish_play_session(play);
        }

        let Some(relay) = &client.relay else {
            return;
        };
        let expected = server.arrivals.expect(self.token);
        let start = first_packet(&self.host, self.port, &hex::encode(self.token)).await;
        if let Err(err) = relay::switch(relay, &self.host, self.port, &start).await {
            warn!(
                "The relay did not lead {name} to {}:{}: {err}",
                self.host, self.port
            );
            pending.transfer(&self.host, self.port).await;
            return;
        }
        let connection = match timeout(ARRIVAL_LIMIT, pending.into_handed()).await {
            Ok(Ok(connection)) => connection,
            Ok(Err(err)) => {
                warn!("The relay did not let go of {name}: {err}");
                return;
            }
            Err(_) => {
                warn!("The relay did not let go of {name}");
                return;
            }
        };
        let hand_over = HandOver {
            config: client.config.load().as_ref().clone(),
            connection,
            configuration: self.configuration,
            play: self.play,
        };
        let received = timeout(ANSWER_LIMIT, async {
            self.channel.send(&hand_over).await?;
            self.channel.receive::<Received>().await
        });
        match received.await {
            Ok(Ok(Received)) => info!("{name} went on to {}:{}", self.host, self.port),
            Ok(Err(err)) => warn!("{}:{} did not take {name}: {err}", self.host, self.port),
            Err(_) => warn!("{}:{} did not take {name} in time", self.host, self.port),
        }
        // The connection only comes back if it did not get to the new server
        let arrival = Arrival {
            profile: client.gameprofile.clone(),
            config: hand_over.config,
            connection: hand_over.connection,
            play: hand_over.play,
            session: None,
            chunks: None,
        };
        if expected.complete(server, arrival).await {
            let _ = self.channel.send(&CameBack).await;
        }
    }
}

impl PendingConnection {
    /// Handles the handshake of another server or a player it sends. `None` if it is from a client.
    pub(super) async fn handle_transfer_handshake(
        &mut self,
        server: &Arc<Server>,
        handshake: &SHandShake,
    ) -> Option<Option<PacketHandlerResult>> {
        let config = config(server)?;
        let (host, token) = handshake.server_address.split_once(MARKER)?;
        if token.is_empty() {
            let offered = self.receive_offer(server, config, host, handshake.server_port);
            if let Err(err) = offered.await {
                debug!("Another server did not send a player: {err}");
            }
            return Some(Some(PacketHandlerResult::Stop));
        }
        Some(self.receive_player(server, token).await)
    }

    /// Talks to another server that wants to send a player.
    async fn receive_offer(
        &mut self,
        server: &Arc<Server>,
        config: &SeamlessTransferConfig,
        host: &str,
        port: u16,
    ) -> Result<(), ChannelError> {
        let late = || ChannelError::from(std::io::Error::from(std::io::ErrorKind::TimedOut));
        let reader = self
            .network_reader
            .reader_mut()
            .ok_or(std::io::ErrorKind::NotConnected)
            .map_err(std::io::Error::from)?;
        let writer = self.network_writer.writer_mut();
        let accept = async {
            let mut channel = Channel::accept(reader, writer, &config.secret).await?;
            let offer: Offer = channel.receive().await?;
            Ok::<_, ChannelError>((channel, offer))
        };
        let (mut channel, offer) = timeout(ANSWER_LIMIT, accept).await.map_err(|_| late())??;

        let profile = GameProfile {
            id: offer.id,
            name: offer.name.clone(),
            properties: Arc::new(offer.properties.clone()).into(),
            profile_actions: None,
        };
        let session = match admit(server, &offer, &profile).await {
            Ok(session) => session,
            Err(reason) => {
                info!(
                    "Refused {}, sent by another server: {}",
                    profile.name,
                    reason.clone().get_text()
                );
                return channel.send(&Answer::Refused { reason }).await;
            }
        };
        let chunks = PreparedChunks::load(server, profile.id, offer.view_distance).await;
        let own_configuration = Fingerprint::of(server);
        let token = rand::random();
        let expected = server.arrivals.expect(token);
        channel.send(&Answer::Welcome { token }).await?;
        let HandOver {
            config,
            connection,
            configuration,
            play,
        } = timeout(OFFER_LIMIT, channel.receive())
            .await
            .map_err(|_| late())??;
        channel.send(&Received).await?;
        let mut play = play.filter(|_| configuration.registries == own_configuration.registries);
        if let Some(play) = &mut play {
            play.wants_tags = configuration.tags != own_configuration.tags;
        }
        let arrival = Arrival {
            profile,
            config,
            connection: connection.arriving_at(host, port),
            play,
            session: Some(session),
            chunks,
        };
        let came_back = async {
            // A server that crashes meanwhile must not stop the player from arriving
            if channel.receive::<CameBack>().await.is_err() {
                std::future::pending::<()>().await;
            }
        };
        tokio::select! {
            _ = expected.complete(server, arrival) => {}
            () = came_back => {}
        }
        Ok(())
    }

    /// Continues the connection of a player. Without a word if that is not possible, which tells
    /// the relay to bring them back.
    async fn receive_player(
        &mut self,
        server: &Arc<Server>,
        token: &str,
    ) -> Option<PacketHandlerResult> {
        let mut bytes = Token::default();
        let known = hex::decode_to_slice(token, &mut bytes).is_ok();
        let Some(arrival) = (if known {
            server.arrivals.take(&bytes).await
        } else {
            None
        }) else {
            debug!("Nobody expects the player of connection {}", self.id);
            return Some(PacketHandlerResult::Stop);
        };
        let name = &arrival.profile.name;
        if let Err(err) = self.restore(arrival.connection, server) {
            warn!("Failed to continue the connection of {name}: {err}");
            return Some(PacketHandlerResult::Stop);
        }
        if arrival.session.is_some() {
            info!("{name} arrives from another server");
        } else {
            info!("{name} comes back because the other server did not take them");
        }
        self.session = arrival.session;
        self.prepared_chunks = arrival.chunks;
        self.continue_play(server, arrival.profile, arrival.config, arrival.play)
            .await
    }

    /// Sends a client to another server with a new connection.
    async fn transfer(&mut self, host: &str, port: u16) {
        if self.version.load() < JavaMinecraftVersion::V_1_20_5 {
            self.kick(TextComponent::translate_cross(
                translation::java::DISCONNECT_LOST,
                translation::java::DISCONNECT_LOST,
                [],
            ))
            .await;
            return;
        }
        let cookie = write_pack_cookie(&self.resource_packs, host, port);
        self.send_packet_now(&CStoreCookie::new(&PACK_COOKIE.to_owned(), &cookie))
            .await;
        self.send_packet_now(&CTransfer::new(host, i32::from(port).into()))
            .await;
        // The client closes the connection
        while self.get_packet().await.is_some() {}
    }
}

/// Checks whether a player may join, like for everybody who logs in, and keeps a place for them.
async fn admit(
    server: &Arc<Server>,
    offer: &Offer,
    profile: &GameProfile,
) -> Result<ReservedSession, TextComponent> {
    let java = &server.advanced_config.networking.java;
    if java.online_mode && !offer.authenticated {
        return Err(TextComponent::translate_cross(
            translation::java::MULTIPLAYER_DISCONNECT_UNVERIFIED_USERNAME,
            translation::bedrock::DISCONNECT_LOGINFAILEDINFO_INVALIDSESSION,
            [],
        ));
    }
    if let Some(reason) = refuses_protocol(server, offer.protocol as u32) {
        return Err(reason);
    }
    if let Some(reason) = can_not_join(profile, &offer.address, server).await {
        return Err(reason);
    }
    let session = server
        .reserve_session(java.max_players, profile)
        .map_err(|(_, message)| message)?;
    pre_login(server, profile, offer.address).await?;
    Ok(session)
}
