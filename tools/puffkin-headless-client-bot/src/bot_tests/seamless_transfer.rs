use std::{
    collections::{HashMap, HashSet},
    io,
    net::{IpAddr, SocketAddr},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use base64::prelude::*;
use puffkin_config::BasicConfiguration;
use puffkin_core::{
    data::VanillaData,
    entity::{player::Player, r#type::from_type},
    server::Server,
};
use puffkin_data::{
    effect::StatusEffect, entity::EntityType, packet::CURRENT_MC_VERSION, potion::Effect,
};
use puffkin_protocol::{
    RawPacket,
    java::{
        client::play::{
            CChunkBatchEnd, CChunkData, CLogin, CPlayerPosition, CRemoveEntities, CRemoveMobEffect,
            CSpawnEntity, CStartConfiguration, CSystemChatMessage, CTransfer, CUnloadChunk,
            CUpdateMobEffect,
        },
        server::play::{SChunkBatch, SPlayerLoaded},
    },
    packet::MultiVersionJavaPacket,
    ser::{NetworkReadExt, ReadingError},
};
use puffkin_util::math::{vector2::Vector2, vector3::Vector3};
use serde_json::Value;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    sync::oneshot,
    time::timeout,
};
use tokio_util::{sync::CancellationToken, task::TaskTracker};
use uuid::Uuid;

use crate::{
    bot::{HeadlessBot, PACKET_TIMEOUT},
    harness,
};

const SECRET: &str = "only the servers of this test know it";
const HOST: &str = "127.0.0.1";
const NAME: &str = "TransferBot";
const TICK: Duration = Duration::from_millis(50);
const WALKED_STEPS: u8 = 20;

struct Switch {
    host: String,
    port: u16,
    start: Vec<u8>,
}

/// What a host can have in front of its servers, written from the documentation: it passes on the
/// bytes of the players without reading them, and leads them to another server when asked.
struct Relay {
    /// The servers by the port at which players reach them.
    servers: Mutex<HashMap<u16, SocketAddr>>,
    control: SocketAddr,
    next_id: AtomicU64,
    connections: Mutex<HashMap<String, oneshot::Sender<Switch>>>,
    /// Whether no other server can be reached.
    broken: AtomicBool,
}

enum End {
    Switch(Switch),
    /// Whether the server said anything before.
    Server(bool),
    Player,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Relay {
    async fn start(tasks: &TaskTracker, cancel: &CancellationToken) -> io::Result<Arc<Self>> {
        let control = TcpListener::bind((HOST, 0)).await?;
        let relay = Arc::new(Self {
            servers: Mutex::default(),
            control: control.local_addr()?,
            next_id: AtomicU64::new(0),
            connections: Mutex::default(),
            broken: AtomicBool::new(false),
        });
        let answering = relay.clone();
        let cancel = cancel.clone();
        tasks.spawn(async move {
            while let Some(Ok((request, _))) = cancel.run_until_cancelled(control.accept()).await {
                let _ = answering.answer(request).await;
            }
        });
        Ok(relay)
    }

    /// Opens a port at which players reach `server`.
    async fn open(
        self: &Arc<Self>,
        server: SocketAddr,
        tasks: &TaskTracker,
        cancel: &CancellationToken,
    ) -> io::Result<SocketAddr> {
        let listener = TcpListener::bind((HOST, 0)).await?;
        let address = listener.local_addr()?;
        lock(&self.servers).insert(address.port(), server);
        let (relay, tasks_clone, cancel) = (self.clone(), tasks.clone(), cancel.clone());
        tasks.spawn(async move {
            while let Some(Ok((player, _))) = cancel.run_until_cancelled(listener.accept()).await {
                let (relay, cancel) = (relay.clone(), cancel.clone());
                tasks_clone.spawn(async move {
                    let _ = cancel
                        .run_until_cancelled(relay.serve(player, server))
                        .await;
                });
            }
        });
        Ok(address)
    }

    /// The request of a server to lead a connection elsewhere.
    async fn answer(&self, request: TcpStream) -> io::Result<()> {
        let mut request = BufReader::new(request);
        let mut path = String::new();
        request.read_line(&mut path).await?;
        let mut length = 0;
        loop {
            let mut header = String::new();
            request.read_line(&mut header).await?;
            if header.trim().is_empty() {
                break;
            }
            if let Some(value) = header.to_ascii_lowercase().strip_prefix("content-length:") {
                length = value.trim().parse().unwrap_or(0);
            }
        }
        let mut body = vec![0; length];
        request.read_exact(&mut body).await?;
        let path = path.split(' ').nth(1).unwrap_or_default();
        let connection = lock(&self.connections).remove(path);
        let accepted = connection
            .zip(serde_json::from_slice(&body).ok().and_then(Switch::parse))
            .is_some_and(|(connection, switch)| connection.send(switch).is_ok());
        let status = if accepted {
            "204 No Content"
        } else {
            "404 Not Found"
        };
        let answer = format!("HTTP/1.1 {status}\r\nConnection: close\r\n\r\n");
        request.write_all(answer.as_bytes()).await
    }

    async fn serve(&self, mut player: TcpStream, mut server: SocketAddr) -> io::Result<()> {
        player.set_nodelay(true)?;
        let mut start = Vec::new();
        let mut before = None;
        loop {
            let end = if before.is_none() || !self.broken.load(Ordering::Relaxed) {
                self.pass_on(&mut player, server, &start).await?
            } else {
                End::Server(false)
            };
            match end {
                End::Switch(switch) => {
                    before = Some(server);
                    start = switch.start;
                    let next = lock(&self.servers).get(&switch.port).copied();
                    server = next
                        .filter(|_| switch.host == HOST)
                        .ok_or(io::ErrorKind::HostUnreachable)?;
                }
                // The new server did not take the player, so they go back
                End::Server(false) if let Some(before) = before.take() => server = before,
                End::Server(_) | End::Player => return Ok(()),
            }
        }
    }

    async fn pass_on(
        &self,
        player: &mut TcpStream,
        server: SocketAddr,
        start: &[u8],
    ) -> io::Result<End> {
        let path = format!("/{}", self.next_id.fetch_add(1, Ordering::Relaxed));
        let (sender, mut switch) = oneshot::channel();
        lock(&self.connections).insert(path.clone(), sender);

        let mut server = TcpStream::connect(server).await?;
        server.set_nodelay(true)?;
        let url = format!("http://{}{path}", self.control);
        let header = proxy_header(player.peer_addr()?, player.local_addr()?, &url);
        server.write_all(&[&header[..], start].concat()).await?;

        let mut from_player = [0; 4096];
        let mut from_server = vec![0; 1 << 16];
        // Whoever continues a connection speaks first
        let mut heard = start.is_empty();
        loop {
            tokio::select! {
                read = player.read(&mut from_player), if heard => match read? {
                    0 => return Ok(End::Player),
                    read => server.write_all(&from_player[..read]).await?,
                },
                read = server.read(&mut from_server) => match read.unwrap_or(0) {
                    0 => return Ok(End::Server(heard)),
                    read => {
                        heard = true;
                        player.write_all(&from_server[..read]).await?;
                    }
                },
                Ok(switch) = &mut switch, if !switch.is_terminated() => {
                    server.shutdown().await?;
                    tokio::io::copy(&mut server, player).await?;
                    return Ok(End::Switch(switch));
                }
            }
        }
    }
}

impl Switch {
    #[expect(clippy::needless_pass_by_value, reason = "for `and_then`")]
    fn parse(body: Value) -> Option<Self> {
        Some(Self {
            host: body["host"].as_str()?.to_owned(),
            port: body["port"].as_u64()?.try_into().ok()?,
            start: BASE64_STANDARD.decode(body["start"].as_str()?).ok()?,
        })
    }
}

/// Version 2 of the PROXY protocol, with the address for requests as the type 0xE9.
fn proxy_header(player: SocketAddr, relay: SocketAddr, url: &str) -> Vec<u8> {
    let mut body = Vec::new();
    for address in [player, relay] {
        if let IpAddr::V4(ip) = address.ip() {
            body.extend(ip.octets());
        }
    }
    body.extend(player.port().to_be_bytes());
    body.extend(relay.port().to_be_bytes());
    body.push(0xE9);
    body.extend((url.len() as u16).to_be_bytes());
    body.extend(url.as_bytes());

    let mut header = b"\r\n\r\n\x00\r\nQUIT\n\x21\x11".to_vec();
    header.extend((body.len() as u16).to_be_bytes());
    header.extend(body);
    header
}

/// How a client gets to another server.
#[derive(Debug, PartialEq, Eq)]
enum Way {
    KeptWorld,
    NewWorld,
    Configuration,
}

/// What a client holds of the server it plays on.
#[derive(Default)]
struct Shown {
    entity_id: i32,
    entities: HashSet<i32>,
    chunks: HashSet<(i32, i32)>,
    effects: HashSet<i32>,
}

impl Shown {
    fn apply(&mut self, packet: &RawPacket) -> Result<(), ReadingError> {
        let mut payload = &packet.payload[..];
        let version = CURRENT_MC_VERSION;
        match packet.id {
            id if id == CLogin::to_id(version) => {
                *self = Self {
                    entity_id: payload.get_i32_be()?,
                    ..Self::default()
                };
            }
            id if id == CSpawnEntity::to_id(version) => {
                self.entities.insert(payload.get_var_int()?.0);
            }
            id if id == CRemoveEntities::to_id(version) => {
                for _ in 0..payload.get_var_int()?.0 {
                    self.entities.remove(&payload.get_var_int()?.0);
                }
            }
            id if id == CChunkData::to_id(version) => {
                self.chunks
                    .insert((payload.get_i32_be()?, payload.get_i32_be()?));
            }
            id if id == CUnloadChunk::to_id(version) => {
                let position = payload.get_i64_be()?;
                self.chunks
                    .remove(&(position as i32, (position >> 32) as i32));
            }
            id if id == CUpdateMobEffect::to_id(version)
                && payload.get_var_int()?.0 == self.entity_id =>
            {
                self.effects.insert(payload.get_var_int()?.0);
            }
            id if id == CRemoveMobEffect::to_id(version)
                && payload.get_var_int()?.0 == self.entity_id =>
            {
                self.effects.remove(&payload.get_var_int()?.0);
            }
            _ => {}
        }
        Ok(())
    }

    /// Plays until the client has its first position on another server.
    async fn follow(&mut self, bot: &mut HeadlessBot) -> Result<Way, String> {
        // They walk on, because they do not know that they are leaving
        let start = bot.position;
        for step in 1..=WALKED_STEPS {
            let position = start.add_raw(f64::from(step) * 0.01, 0.0, 0.0);
            bot.move_to(position, true).await?;
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        let mut way = Way::KeptWorld;
        loop {
            let packet = bot.next_packet().await?;
            self.apply(&packet).map_err(|err| err.to_string())?;
            match packet.id {
                id if id == CStartConfiguration::to_id(CURRENT_MC_VERSION) => {
                    bot.configure_again().await?;
                    return Ok(Way::Configuration);
                }
                id if id == CLogin::to_id(CURRENT_MC_VERSION) => way = Way::NewWorld,
                id if id == CChunkBatchEnd::to_id(CURRENT_MC_VERSION) => {
                    let chunks_per_tick = 9.0;
                    bot.send_packet(&SChunkBatch { chunks_per_tick }).await?;
                }
                id if id == CPlayerPosition::to_id(CURRENT_MC_VERSION) => {
                    bot.confirm_position(&packet).await?;
                    if way == Way::NewWorld {
                        bot.send_packet(&SPlayerLoaded).await?;
                    }
                    return Ok(way);
                }
                _ => {}
            }
        }
    }
}

/// A server of the network and the port at which players reach it.
struct NetworkServer {
    server: Arc<Server>,
    address: SocketAddr,
    _folder: tempfile::TempDir,
}

impl NetworkServer {
    async fn start(
        relay: &Arc<Relay>,
        hardcore: bool,
        tasks: &TaskTracker,
        cancel: &CancellationToken,
    ) -> Result<Self, String> {
        let folder = tempfile::tempdir().map_err(|err| err.to_string())?;
        let (basic_config, mut advanced_config) = harness::test_configs(&folder);
        let basic_config = BasicConfiguration {
            hardcore,
            ..basic_config
        };
        let seamless_transfer = &mut advanced_config.networking.java.seamless_transfer;
        seamless_transfer.enabled = true;
        SECRET.clone_into(&mut seamless_transfer.secret);
        advanced_config.networking.proxy.enabled = true;
        advanced_config.networking.proxy.haproxy.enabled = true;
        let server = Server::new(
            basic_config,
            advanced_config,
            VanillaData::default(),
            Vec::new(),
            puffkin_content::CONTENT,
        )
        .await
        .map_err(|err| format!("Failed to initialize a server of the network: {err}"))?;
        harness::prepare_spawn_chunk(&server).await;
        let world = server.worlds.load()[0].clone();
        let level_info = world.level_info.load();
        let spawn = Vector3::new(
            f64::from(level_info.spawn_x),
            f64::from(level_info.spawn_y) + 2.0,
            f64::from(level_info.spawn_z),
        );
        // Every client here sees it
        let neighbor = from_type(&EntityType::ARMOR_STAND, spawn, &world, Uuid::new_v4());
        neighbor.get_entity().set_has_no_gravity(true);
        if !world.spawn_entity(neighbor) {
            return Err("Could not spawn a neighbor".to_owned());
        }

        let listener = TcpListener::bind((HOST, 0))
            .await
            .map_err(|err| err.to_string())?;
        let own_address = listener.local_addr().map_err(|err| err.to_string())?;
        harness::spawn_java_listener(listener, server.clone(), cancel.clone(), tasks);
        let address = relay
            .open(own_address, tasks, cancel)
            .await
            .map_err(|err| err.to_string())?;
        let (ticking, cancel) = (server.clone(), cancel.clone());
        tasks.spawn(async move {
            let mut ticks = tokio::time::interval(TICK);
            while cancel.run_until_cancelled(ticks.tick()).await.is_some() {
                ticking.tick();
            }
        });
        Ok(Self {
            server,
            address,
            _folder: folder,
        })
    }

    fn has_bot(&self) -> bool {
        self.server.get_player_by_name(NAME).is_some()
    }

    fn bot(&self) -> Result<Arc<Player>, String> {
        let player = self.server.get_player_by_name(NAME);
        player.ok_or_else(|| "The bot is not there".to_owned())
    }

    /// The client must have nothing left of another server, and be able to go on here.
    async fn check_arrival(&self, bot: &mut HeadlessBot, shown: &Shown) -> Result<(), String> {
        let player = self.bot()?;
        if player.entity_id() != shown.entity_id {
            return Err("The client has another entity ID than the server".to_owned());
        }
        if !shown.effects.is_empty() {
            return Err("The client kept an effect of the other server".to_owned());
        }
        // All servers of this test count their entities together
        let world = player.world();
        let stranger = shown
            .entities
            .iter()
            .find(|id| world.get_entity_by_id(**id).is_none());
        if let Some(id) = stranger {
            return Err(format!("The client kept entity {id} of the other server"));
        }
        let is_known = |&(x, z): &(i32, i32)| {
            let sender = player.chunk_sender.lock();
            let sender = sender.unwrap_or_else(PoisonError::into_inner);
            sender.is_chunk_sent(&Vector2::new(x, z))
        };
        if shown.chunks.is_empty() || !shown.chunks.iter().all(is_known) {
            return Err("The client has other chunks than the server thinks".to_owned());
        }
        let target = bot.position.add_raw(0.5, 0.0, 0.0);
        for position in [bot.position, target] {
            bot.move_to(position, true).await?;
            let arrives = async {
                while player.position() != position {
                    tokio::time::sleep(TICK).await;
                }
            };
            if timeout(TICK * 20, arrives).await.is_err() {
                return Err("The bot cannot walk on the new server".to_owned());
            }
        }
        Ok(())
    }

    /// Whether the player arrives at `to`, which is only the case after they left here.
    async fn send_bot_to(&self, to: &Self) -> Result<bool, String> {
        let player = self.bot()?;
        player.add_effect(Effect::new(&StatusEffect::SPEED, 600, 0));
        let transfer = player
            .transfer(HOST, to.address.port())
            .ok_or("The transfer did not start")?;
        Ok(transfer.finish().await.is_some())
    }

    /// Sends the player to `to` and checks what their client does. How long they were on neither
    /// server.
    async fn lead_bot_to(
        &self,
        to: &Self,
        bot: &mut HeadlessBot,
        shown: &mut Shown,
        expected: Way,
    ) -> Result<Duration, String> {
        let ((sent, left), (way, arrived)) = tokio::join!(
            async { (self.send_bot_to(to).await, Instant::now()) },
            async { (shown.follow(bot).await, Instant::now()) },
        );
        if !sent? {
            return Err("The bot was not sent".to_owned());
        }
        let way = way?;
        if way != expected {
            return Err(format!("Expected {expected:?}, got {way:?}"));
        }
        Ok(arrived.duration_since(left))
    }
}

/// Sends a player to another server and back over one connection, then to a server that does not
/// want them and to one that nobody can reach.
pub async fn run_seamless_transfer_test(summary_lines: &mut Vec<String>) -> Result<(), String> {
    let tasks = TaskTracker::new();
    let cancel = CancellationToken::new();
    let relay = Relay::start(&tasks, &cancel)
        .await
        .map_err(|err| err.to_string())?;
    let lobby = NetworkServer::start(&relay, false, &tasks, &cancel).await?;
    let game = NetworkServer::start(&relay, false, &tasks, &cancel).await?;
    let hardcore = NetworkServer::start(&relay, true, &tasks, &cancel).await?;

    let result = timeout(
        PACKET_TIMEOUT,
        run_transfers(&relay, &lobby, &game, &hardcore, summary_lines),
    )
    .await
    .unwrap_or_else(|_| Err("The seamless transfers took too long".to_owned()));

    // They still wait for players who could come back
    let servers = [&lobby.server, &game.server, &hardcore.server];
    for server in servers {
        server.stop();
    }
    cancel.cancel();
    tasks.close();
    tasks.wait().await;
    for server in servers {
        for player in server.get_all_players() {
            player.remove().await;
            server.remove_player(&player);
        }
        server.shutdown().await;
    }
    result
}

async fn run_transfers(
    relay: &Relay,
    lobby: &NetworkServer,
    game: &NetworkServer,
    hardcore: &NetworkServer,
    summary_lines: &mut Vec<String>,
) -> Result<(), String> {
    let mut bot = HeadlessBot::connect_and_join(lobby.address, NAME).await?;
    let mut shown = Shown {
        entity_id: lobby.bot()?.entity_id(),
        ..Shown::default()
    };
    let own_address = lobby.bot()?.client.address();

    for (from, to, way) in [
        (lobby, game, Way::KeptWorld),
        (game, lobby, Way::KeptWorld),
        (lobby, hardcore, Way::NewWorld),
        (hardcore, game, Way::NewWorld),
        (game, lobby, Way::KeptWorld),
        (lobby, game, Way::KeptWorld),
    ] {
        let name = format!("{way:?}");
        let took = from.lead_bot_to(to, &mut bot, &mut shown, way).await?;
        if from.has_bot() {
            return Err("The bot is on two servers".to_owned());
        }
        if to.bot()?.client.address() != own_address {
            return Err("The new server has another address for the bot".to_owned());
        }
        to.check_arrival(&mut bot, &shown).await?;
        summary_lines.push(format!(
            "[PASS] bot:seamless_transfer {name} ({}ms)",
            took.as_millis()
        ));
    }

    // The bot is in the game now, and the lobby closes
    lobby.server.white_list.store(true, Ordering::Relaxed);
    if game.send_bot_to(lobby).await? {
        return Err("The bot was sent to a server that refused them".to_owned());
    }
    while bot.next_packet().await?.id != CSystemChatMessage::to_id(CURRENT_MC_VERSION) {}
    if !game.has_bot() || lobby.has_bot() {
        return Err("The bot did not stay after it was refused".to_owned());
    }
    lobby.server.white_list.store(false, Ordering::Relaxed);
    summary_lines.push("[PASS] bot:seamless_transfer_refused".to_owned());

    relay.broken.store(true, Ordering::Relaxed);
    game.lead_bot_to(lobby, &mut bot, &mut shown, Way::KeptWorld)
        .await?;
    if !game.has_bot() || lobby.has_bot() {
        return Err("The bot did not come back".to_owned());
    }
    game.check_arrival(&mut bot, &shown).await?;
    summary_lines.push("[PASS] bot:seamless_transfer_comes_back".to_owned());

    // Nobody knows what such a client shows
    let player = game.bot()?;
    let client = player.client.java().ok_or("The bot is not a Java player")?;
    client.sent_raw_packets.store(true, Ordering::Relaxed);
    relay.broken.store(false, Ordering::Relaxed);
    game.lead_bot_to(lobby, &mut bot, &mut shown, Way::Configuration)
        .await?;
    summary_lines.push("[PASS] bot:seamless_transfer Configuration".to_owned());

    // A relay that forgot the connection leaves only the transfer packet
    lock(&relay.connections).clear();
    let (sent, transfer) = tokio::join!(lobby.send_bot_to(game), async {
        while bot.next_packet().await?.id != CTransfer::to_id(CURRENT_MC_VERSION) {}
        Ok::<_, String>(())
    });
    if !sent? {
        return Err("The bot was not sent".to_owned());
    }
    transfer?;
    summary_lines.push("[PASS] bot:seamless_transfer_without_relay".to_owned());
    Ok(())
}
