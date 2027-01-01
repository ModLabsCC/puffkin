//! Sends players to another server of the network over the connection they already have.
//!
//! 1. The old server connects to the Java port of the new one, says that it knows the secret of
//!    the network, and asks whether the player may come. They keep playing until the answer.
//! 2. The player leaves the old server like everybody else, but the connection stays open.
//! 3. The old server asks the [`relay`] to lead the connection to the new server, or gives it to a
//!    server on the [`same_machine`] itself. It tells the new one how to go on with it.
//! 4. From a relay, the connection arrives with a token. The player joins like a new one, without
//!    a login. The client keeps its world, gets a new one or goes to the configuration phase,
//!    whichever is the first that is possible (see [`PlaySession`]).
//!
//! If the connection cannot get to the new server, it comes back, from a relay with the same
//! token, and the player joins the old server again.

use std::fmt::Display;
use std::net::SocketAddr;
use std::num::NonZero;
use std::sync::{Arc, PoisonError, atomic::Ordering};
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
    io::{AsyncRead, AsyncWrite},
    net::{
        TcpStream,
        tcp::{OwnedReadHalf, OwnedWriteHalf},
    },
    time::timeout,
};
use tracing::{debug, info, warn};
use uuid::Uuid;

use super::{
    JavaClient, JavaReadHalf, JavaWriteHalf,
    client_configuration::Fingerprint,
    client_packs::{ClientPack, PACK_COOKIE, write_pack_cookie},
    hand_over::{HandedConnection, PlaySession, ShownWorld, kept_packs},
    handshake::{is_translated_by_plugin, refuses_protocol},
    login::pre_login,
    pending::PendingConnection,
};
use crate::{
    entity::{
        KeptId,
        player::{Player, TransferArrival, TransferError, TransferWay},
    },
    net::{
        GameProfile, PacketHandlerResult, PacketRateLimiter, PlayerConfig, can_not_join,
        proxy::switch,
    },
    plugin::events::player::{PlayerTransferArriveEvent, PlayerTransferReadyEvent},
    server::{ReservedSession, Server},
};

mod arrivals;
mod channel;
mod prepared_chunks;
mod relay;
#[cfg(target_os = "linux")]
mod same_machine;
#[cfg(not(target_os = "linux"))]
#[path = "same_machine_unsupported.rs"]
mod same_machine;

pub use arrivals::Arrivals;
use arrivals::{ARRIVAL_LIMIT, Arrival, Token};
use channel::{Channel, ChannelError};
pub use prepared_chunks::PreparedChunks;
use same_machine::{Meeting, Passage};

/// Follows the host in the handshake of a connection that is not from a client. The number changes
/// whenever a message below does, or a type in it: servers with another one use the transfer
/// packet. New fields with a default are fine. Behind it is the token of a player, or the UUID of
/// one whom a server wants to talk about.
const MARKER: &str = "\0puffkin-transfer-5\0";

const CONNECT_LIMIT: Duration = Duration::from_secs(3);
/// The same if something else leads to the other server, which may have to wake it first.
const LED_CONNECT_LIMIT: Duration = Duration::from_secs(25);
/// How long the new server may take to decide, which can include a plugin that loads the player.
const ANSWER_LIMIT: Duration = Duration::from_secs(5);
/// How long plugins may hold a player whom the new server waits for.
const HOLD_LIMIT: Duration = Duration::from_secs(10);
const MAX_DATA_BYTES: usize = 64 * 1024;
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
    shown: Option<ShownClient>,
    /// Where the new server gets the connection from, if no relay leads it there.
    #[serde(default)]
    meeting: Option<Uuid>,
}

/// What a client shows that can stay in the game.
#[derive(Serialize, Deserialize)]
struct ShownClient {
    /// What it learned in the configuration phase.
    configuration: Fingerprint,
    packs: Vec<ClientPack>,
    entity_id: i32,
    world: ShownWorld,
}

#[derive(Serialize, Deserialize)]
enum Answer {
    Welcome {
        token: Token,
        way: TransferWay,
    },
    Refused {
        reason: TextComponent,
    },
    /// The connection cannot get there.
    OutOfReach,
}

/// What the old server says once the player has left it.
#[derive(Serialize, Deserialize)]
struct HandOver {
    config: PlayerConfig,
    connection: HandedConnection,
    play: Option<Box<PlaySession>>,
    /// For the plugins of the new server.
    data: Vec<u8>,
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
    /// They are not wanted there, or not now.
    Stays(TransferError),
}

/// A player whom the new server waits for.
pub struct Departure {
    channel: Channel<OwnedReadHalf, OwnedWriteHalf>,
    token: Token,
    host: String,
    port: u16,
    data: Vec<u8>,
    /// `None` if a relay leads the connection.
    passage: Option<Passage>,
    /// Set in the tick in which the player leaves.
    play: Option<Box<PlaySession>>,
}

/// A connection whose player joins this server, again or for the first time.
type Joining = (PendingConnection, GameProfile, PlayerConfig);

/// Lets a player stay when this ends before they have left, also because whoever waited for it gave
/// up.
pub struct Leaving<'a>(pub &'a JavaClient);

impl Drop for Leaving<'_> {
    fn drop(&mut self) {
        let mut departure = (self.0.departure.lock()).unwrap_or_else(PoisonError::into_inner);
        // `leave` has the same lock
        if !self.0.is_detached() {
            *departure = None;
        }
        self.0.transferring.store(false, Ordering::Release);
    }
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
async fn first_packet(host: &str, port: u16, player: impl Display) -> Vec<u8> {
    let handshake = SHandShake {
        protocol_version: VarInt(CURRENT_MC_VERSION.protocol_version()),
        server_address: format!("{host}{MARKER}{player}").into(),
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
    let has_way = switch::is_in_front(server)
        || config(server).is_some()
            && (client.relay.is_some() || same_machine::can_give(server, client))
            // Older clients have no configuration phase
            && client.version.load() >= JavaMinecraftVersion::V_1_20_2;
    // Players who leave because the server stops have no time to wait
    has_way && !server.stop_token.is_cancelled()
}

/// Sends a player to another server. They keep playing until that one agrees and plugins let go.
pub async fn send(
    server: &Arc<Server>,
    player: &Arc<Player>,
    client: &JavaClient,
    host: &str,
    port: u16,
    data: Vec<u8>,
) -> Result<TransferWay, NotSent> {
    if switch::is_in_front(server) {
        return switch::switch(server, player, client, host, port, data).await;
    }
    let impossible = |reason: &dyn ToString| NotSent::Impossible(reason.to_string());
    let config = config(server).ok_or_else(|| impossible(&"It is not enabled"))?;
    let prepare = async {
        let (mut departure, way) = ask(server, config, player, client, host, port).await?;
        departure.data = hold(server, player, host, port, way, data).await?;
        Ok((departure, way))
    };
    let (departure, way) = unless_gone(server, client, prepare).await?;
    client.leave_with(departure);
    tokio::select! {
        // `leave` does it in the next tick
        () = client.await_close_interrupt() => {}
        () = server.stop_token.cancelled() => {}
    }
    if client.is_detached() {
        Ok(way)
    } else {
        Err(impossible(&"The player left"))
    }
}

/// Waits until plugins let a player go whom another server waits for. Returns what goes along.
pub async fn hold(
    server: &Arc<Server>,
    player: &Arc<Player>,
    host: &str,
    port: u16,
    way: TransferWay,
    data: Vec<u8>,
) -> Result<Vec<u8>, NotSent> {
    let event = PlayerTransferReadyEvent::new(player.clone(), host.to_owned(), port, way, data);
    let handled = timeout(HOLD_LIMIT, server.plugin_manager.fire(server, event)).await;
    let name = &player.gameprofile.name;
    let event = handled.map_err(|_| {
        warn!("{name} stays, a plugin held them for more than {HOLD_LIMIT:?}");
        NotSent::Stays(TransferError::Cancelled)
    })?;
    if event.cancelled {
        return Err(NotSent::Stays(TransferError::Cancelled));
    }
    if event.data.len() > MAX_DATA_BYTES {
        let len = event.data.len();
        warn!("{name} stays, a plugin gave them {len} bytes instead of up to {MAX_DATA_BYTES}");
        return Err(NotSent::Stays(TransferError::Failed));
    }
    Ok(event.data)
}

/// Gives up on `prepare` once the player or this server is gone.
pub async fn unless_gone<T>(
    server: &Server,
    client: &JavaClient,
    prepare: impl Future<Output = Result<T, NotSent>>,
) -> Result<T, NotSent> {
    let impossible = |reason: &str| Err(NotSent::Impossible(reason.to_owned()));
    tokio::select! {
        prepared = prepare => prepared,
        () = server.stop_token.cancelled() => impossible("The server stops"),
        () = client.await_close_interrupt() => impossible("The player left"),
    }
}

/// Lets a player go whom another server waits for, in the tick.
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
    player.end_play_session(client);
    // Chunks and entities can still be sent until then
    let play = client.detach_with(|| player.play_session(client, server, true));
    departure.play = play.flatten().map(Box::new);
}

async fn ask(
    server: &Server,
    config: &SeamlessTransferConfig,
    player: &Player,
    client: &JavaClient,
    host: &str,
    port: u16,
) -> Result<(Departure, TransferWay), NotSent> {
    let through = config.through.as_str();
    let impossible = |reason: &dyn ToString| NotSent::Impossible(reason.to_string());
    let connect = async {
        let stream = if through.is_empty() {
            TcpStream::connect((host, port)).await?
        } else {
            TcpStream::connect(through).await?
        };
        stream.set_nodelay(true)?;
        let (reader, mut writer) = stream.into_split();
        let start = first_packet(host, port, player.gameprofile.id).await;
        tokio::io::AsyncWriteExt::write_all(&mut writer, &start).await?;
        Channel::connect(reader, writer, &config.secret).await
    };
    let limit = if through.is_empty() {
        CONNECT_LIMIT
    } else {
        LED_CONNECT_LIMIT
    };
    let mut channel = timeout(limit, connect)
        .await
        .map_err(|_| impossible(&"There is no answer"))?
        .map_err(|err: ChannelError| impossible(&err))?;

    let (id, meeting) = if client.relay.is_none() {
        let meeting = Meeting::open(&config.socket_folder);
        let (id, meeting) = meeting.map_err(|err| {
            warn!("Failed to open a socket for the other server: {err}");
            impossible(&err)
        })?;
        (Some(id), Some(meeting))
    } else {
        (None, None)
    };
    let networking = &server.advanced_config.networking;
    let offer = Offer {
        id: player.gameprofile.id,
        name: player.gameprofile.name.clone(),
        properties: player.gameprofile.properties.load().to_vec(),
        authenticated: networking.java.online_mode || networking.proxy.logs_players_in(),
        address: client.address,
        protocol: client.version.load().protocol_version(),
        view_distance: player.config.load().view_distance,
        shown: client.can_stay_in_game().then(|| ShownClient {
            configuration: Fingerprint::of(server),
            packs: client.packs().clone(),
            entity_id: player.entity_id(),
            world: ShownWorld::of(server, &player.world()),
        }),
        meeting: id,
    };
    let answer = timeout(ANSWER_LIMIT, async {
        channel.send(&offer).await?;
        channel.receive().await
    });
    let refused = |reason| NotSent::Stays(TransferError::Refused(reason));
    let failed = |reason: String| refused(TextComponent::text(reason));
    match answer.await {
        Ok(Ok(Answer::Welcome { token, way })) => {
            let passage = match meeting {
                Some(meeting) => {
                    let met = timeout(CONNECT_LIMIT, meeting.accept(&token)).await;
                    let late = |_| impossible(&"The other server does not take the connection");
                    Some(met.map_err(late)?.map_err(|err| impossible(&err))?)
                }
                None => None,
            };
            let departure = Departure {
                channel,
                token,
                host: host.to_owned(),
                port,
                data: Vec::new(),
                passage,
                play: None,
            };
            Ok((departure, way))
        }
        Ok(Ok(Answer::Refused { reason })) => Err(refused(reason)),
        Ok(Ok(Answer::OutOfReach)) => Err(impossible(&"The other server is on another machine")),
        Ok(Err(err)) => Err(failed(format!("The other server did not answer: {err}"))),
        Err(_) => Err(failed("The other server took too long".to_owned())),
    }
}

impl JavaClient {
    pub fn transfer_arrival(&self) -> Option<TransferArrival> {
        self.arrival
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Tells plugins once that a player from another server sees the world.
    pub fn tick_arrival(&self, player: &Player) {
        let Some(ticks) = self.arrival_ticks.load() else {
            return;
        };
        if ticks > 0 && !player.sees_surroundings() {
            self.arrival_ticks.store(Some(ticks - 1));
            return;
        }
        self.arrival_ticks.store(None);
        let player = self.player.load_full().as_ref().clone();
        if let Some((player, arrival)) = player.zip(self.transfer_arrival())
            && let Some(server) = player.world().server.upgrade()
        {
            let event = PlayerTransferArriveEvent { player, arrival };
            server.clone().spawn_task(async move {
                server.plugin_manager.fire(&server, event).await;
            });
        }
    }
}

impl HandOver {
    /// For a player who comes back.
    fn into_arrival(self, profile: GameProfile) -> Arrival {
        Arrival {
            profile,
            config: self.config,
            connection: self.connection,
            play: self.play,
            data: self.data,
            session: None,
            chunks: None,
        }
    }
}

impl Departure {
    /// Hands over the connection of a player who has left this server. Returns it if they come back
    /// and have to join again.
    pub async fn finish(
        mut self,
        server: &Arc<Server>,
        player: &Player,
        client: &JavaClient,
    ) -> Option<Joining> {
        let name = &client.gameprofile.name;
        let Some((reader, writer, connection)) = client.take_connection() else {
            debug!("{name} disconnected on the way to another server");
            return None;
        };
        if let Some(play) = &mut self.play {
            player.finish_play_session(play);
        }
        let Some(passage) = self.passage.take() else {
            let mut pending = PendingConnection::continuing(server, client, reader, writer);
            match pending.restore(connection, server) {
                Ok(()) => self.finish_by_relay(server, client, pending).await,
                Err(err) => warn!("Failed to continue the connection of {name}: {err}"),
            }
            return None;
        };

        let hand_over = self.hand_over(client, connection);
        if self.tell(name, &hand_over).await
            && let Some(socket) = &client.socket
        {
            if passage.give(socket).await {
                info!("{name} went on to {}:{}", self.host, self.port);
                return None;
            }
            warn!("{}:{} did not take {name}", self.host, self.port);
        }
        let _ = self.channel.send(&CameBack).await;
        let arrival = hand_over.into_arrival(client.gameprofile.clone());
        PendingConnection::continuing(server, client, reader, writer)
            .come_back(server, arrival)
            .await
    }

    async fn finish_by_relay(
        mut self,
        server: &Server,
        client: &JavaClient,
        mut pending: PendingConnection,
    ) {
        let name = &client.gameprofile.name;
        let Some(relay) = &client.relay else {
            return;
        };
        let expected = server.arrivals.expect(self.token);
        let start = first_packet(&self.host, self.port, hex::encode(self.token)).await;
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
        let hand_over = self.hand_over(client, connection);
        if self.tell(name, &hand_over).await {
            info!("{name} went on to {}:{}", self.host, self.port);
        }
        // The connection only comes back if it did not get to the new server
        let arrival = hand_over.into_arrival(client.gameprofile.clone());
        if expected.complete(server, arrival).await {
            let _ = self.channel.send(&CameBack).await;
        }
    }

    fn hand_over(&mut self, client: &JavaClient, connection: HandedConnection) -> HandOver {
        HandOver {
            config: client.config.load().as_ref().clone(),
            connection,
            play: self.play.take(),
            data: std::mem::take(&mut self.data),
        }
    }

    /// Tells the new server how to go on with the player. Whether it knows now.
    async fn tell(&mut self, name: &str, hand_over: &HandOver) -> bool {
        let received = timeout(ANSWER_LIMIT, async {
            self.channel.send(hand_over).await?;
            self.channel.receive::<Received>().await
        });
        match received.await {
            Ok(Ok(Received)) => return true,
            Ok(Err(err)) => warn!("{}:{} did not take {name}: {err}", self.host, self.port),
            Err(_) => warn!("{}:{} did not take {name} in time", self.host, self.port),
        }
        false
    }
}

impl PendingConnection {
    /// The connection of a player who has left this server.
    fn continuing(
        server: &Arc<Server>,
        client: &JavaClient,
        reader: JavaReadHalf,
        writer: JavaWriteHalf,
    ) -> Self {
        let limiter = &server.advanced_config.networking.java.packet_limiter;
        let mut pending = Self::from_transport(
            reader,
            writer,
            client.address,
            client.id,
            PacketRateLimiter::from_config(limiter),
            Arc::downgrade(server),
        );
        pending.socket.clone_from(&client.socket);
        pending.connection_state.store(ConnectionState::Play);
        pending
    }

    /// Handles the handshake of another server or a player it sends. `None` if it is from a client.
    pub(super) async fn handle_transfer_handshake(
        &mut self,
        server: &Arc<Server>,
        handshake: &SHandShake,
    ) -> Option<Option<PacketHandlerResult>> {
        let config = config(server)?;
        let (host, token) = handshake.server_address.split_once(MARKER)?;
        if let Ok(id) = Uuid::try_parse(token) {
            let offered = self.receive_offer(server, config, host, handshake.server_port, id);
            let Some((stream, arrival)) = offered.await.unwrap_or_else(|err| {
                debug!("Another server did not send a player: {err}");
                None
            }) else {
                return Some(Some(PacketHandlerResult::Stop));
            };
            // The servers have nothing left to say, and the player takes the place of the old one
            *self = Self::new(
                stream,
                arrival.connection.address(),
                self.id,
                PacketRateLimiter::from_config(
                    &server.advanced_config.networking.java.packet_limiter,
                ),
                Arc::downgrade(server),
            );
            return Some(self.receive_arrival(server, arrival).await);
        }
        Some(self.receive_player(server, token).await)
    }

    /// Talks to another server that wants to send a player. Returns their connection if that server
    /// gives it to this one itself.
    async fn receive_offer(
        &mut self,
        server: &Arc<Server>,
        config: &SeamlessTransferConfig,
        host: &str,
        port: u16,
        id: Uuid,
    ) -> Result<Option<(TcpStream, Arrival)>, ChannelError> {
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
        // What led the other server here only knows the player that it named first
        if offer.id != id {
            return Err(std::io::Error::from(std::io::ErrorKind::InvalidData).into());
        }

        let token = rand::random();
        let passage = match offer.meeting {
            Some(id) => match Passage::connect(&config.socket_folder, id, &token).await {
                Ok(passage) => Some(passage),
                Err(err) => {
                    debug!("Another server is out of reach: {err}");
                    channel.send(&Answer::OutOfReach).await?;
                    return Ok(None);
                }
            },
            None => None,
        };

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
                channel.send(&Answer::Refused { reason }).await?;
                return Ok(None);
            }
        };
        let chunks = PreparedChunks::load(server, profile.id, offer.view_distance).await;
        let own_configuration = Fingerprint::of(server);
        let version = JavaMinecraftVersion::from_protocol(offer.protocol as u32);
        let shown = offer.shown.filter(|shown| {
            shown.configuration.registries == own_configuration.registries
                // It would know nothing about the client
                && !is_translated_by_plugin(server, version)
        });
        let way = match &shown {
            Some(shown) => way_for(server, shown, version, chunks.as_ref(), host, port).await,
            None => TransferWay::Configuration,
        };
        let expected = server.arrivals.expect(token);
        channel.send(&Answer::Welcome { token, way }).await?;
        let HandOver {
            config,
            connection,
            play,
            data,
        } = timeout(OFFER_LIMIT, channel.receive())
            .await
            .map_err(|_| late())??;
        channel.send(&Received).await?;
        let play = play.zip(shown).map(|(mut play, shown)| {
            play.wants_tags = shown.configuration.tags != own_configuration.tags;
            play
        });
        let arrival = Arrival {
            profile,
            config,
            connection: connection.arriving_at(host, port),
            play,
            data,
            session: Some(session),
            chunks,
        };
        if let Some(passage) = passage {
            let stream = take_connection(passage, &mut channel).await?;
            return Ok(stream.map(|stream| (stream, arrival)));
        }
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
        Ok(None)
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
        self.receive_arrival(server, arrival).await
    }

    /// Lets a player who did not get to another server join this one again.
    async fn come_back(mut self, server: &Arc<Server>, arrival: Arrival) -> Option<Joining> {
        let join = async {
            match self.receive_arrival(server, arrival).await {
                Some(result) => result,
                None => self.handle_login_sequence(server).await,
            }
        };
        let result = tokio::select! {
            result = join => result,
            () = server.stop_token.cancelled() => PacketHandlerResult::Stop,
        };
        match result {
            PacketHandlerResult::ReadyToPlay(profile, config) => Some((self, profile, config)),
            PacketHandlerResult::Stop => None,
        }
    }

    async fn receive_arrival(
        &mut self,
        server: &Arc<Server>,
        arrival: Arrival,
    ) -> Option<PacketHandlerResult> {
        let name = &arrival.profile.name;
        if let Err(err) = self.restore(arrival.connection, server) {
            warn!("Failed to continue the connection of {name}: {err}");
            return Some(PacketHandlerResult::Stop);
        }
        let came_back = arrival.session.is_none();
        if came_back {
            info!("{name} comes back because the other server did not take them");
        } else {
            info!("{name} arrives from another server");
        }
        self.arrival = Some(TransferArrival {
            way: TransferWay::Configuration,
            data: arrival.data,
            came_back,
        });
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

/// Takes the connection of a player from the old server. `None` if that has kept it.
async fn take_connection<R: AsyncRead + Unpin, W: AsyncWrite + Unpin>(
    passage: Passage,
    channel: &mut Channel<R, W>,
) -> Result<Option<TcpStream>, ChannelError> {
    let taken = timeout(ANSWER_LIMIT, passage.take()).await;
    let (stream, is_known) = taken.map_err(std::io::Error::from)??;
    if is_known {
        return Ok(Some(stream));
    }
    // Then the old server has either stopped waiting, or stopped altogether
    let answer = timeout(ANSWER_LIMIT, channel.receive::<CameBack>()).await;
    Ok(matches!(answer, Ok(Err(_))).then_some(stream))
}

/// The first way that is possible for a client that can stay in the game.
async fn way_for(
    server: &Server,
    shown: &ShownClient,
    version: JavaMinecraftVersion,
    chunks: Option<&PreparedChunks>,
    host: &str,
    port: u16,
) -> TransferWay {
    let packs = kept_packs(server, version, host, port, &shown.packs, true).await;
    if packs.is_none() {
        return TransferWay::Configuration;
    }
    let has_world =
        chunks.is_some_and(|chunks| shown.world == ShownWorld::of(server, chunks.world()));
    if has_world && !KeptId::is_taken(shown.entity_id, server) {
        TransferWay::SameWorld
    } else {
        TransferWay::NewWorld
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
