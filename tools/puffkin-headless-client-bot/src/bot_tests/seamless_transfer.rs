use std::{
    collections::{HashMap, HashSet},
    io,
    net::{IpAddr, SocketAddr},
    num::{NonZero, NonZeroI32},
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
    entity::{
        player::{Player, TransferArrival, TransferError, TransferRequest, TransferWay},
        r#type::from_type,
    },
    net::java::{JavaClient, split_packet},
    plugin::{
        BoxFuture, EventPriority, EventRwHandler,
        events::player::{PlayerTransferArriveEvent, PlayerTransferReadyEvent},
    },
    server::Server,
};
use puffkin_data::{
    effect::StatusEffect, entity::EntityType, packet::CURRENT_MC_VERSION, potion::Effect,
};
use puffkin_inventory::{
    SimpleInventory,
    generic_container_screen_handler::create_generic_9x3,
    player::player_inventory::PlayerInventory,
    screen_handler::{InventoryPlayer, ScreenHandlerFactory, SharedScreenHandler},
};
use puffkin_protocol::{
    ClientPacket, RawPacket, VarInt,
    java::{
        client::play::{
            BosseventAction, CBossEvent, CChunkBatchEnd, CChunkData, CCloseContainer,
            CCustomPayload, CGameEvent, CLogin, COpenScreen, CPlayerInfoUpdate, CPlayerPosition,
            CRemoveEntities, CRemoveMobEffect, CRemovePlayerInfo, CSetCamera, CSpawnEntity,
            CStartConfiguration, CSystemChatMessage, CTitleText, CTransfer, CUnloadChunk,
            CUpdateMobEffect, CWaypoint, GameEvent, Player as PlayerInfo, PlayerAction,
            PlayerInfoFlags, WaypointIcon,
        },
        server::play::{SChunkBatch, SClientInformationPlay, SCustomPayload},
    },
    packet::MultiVersionJavaPacket,
    ser::{NetworkReadExt, NetworkReadSliceExt, ReadingError},
};
use puffkin_util::{
    math::{position::BlockPos, vector2::Vector2, vector3::Vector3},
    text::TextComponent,
    version::JavaMinecraftVersion,
};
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

/// What goes along with the bot, before the plugin adds its name.
const DATA: &str = "from ";
const SECRET: &str = "only the servers of this test know it";
const HOST: &str = "127.0.0.1";
const PROXY_CHANNEL: &str = "bungeecord:main";
const NAME: &str = "TransferBot";
/// Everything that a plugin shows with raw packets.
const RAW: Uuid = Uuid::from_u128(0x7261_7700_0000_4000_8000_0000_0000_0001);
/// The oldest that stays in the game, one from the middle and the one before the current.
const OLDER_VERSIONS: [JavaMinecraftVersion; 3] = [
    JavaMinecraftVersion::V_1_20_2,
    JavaMinecraftVersion::V_1_21_11,
    JavaMinecraftVersion::V_26_3,
];
const TICK: Duration = Duration::from_millis(50);
const WALKED_STEPS: u8 = 20;
/// How long the plugin of a server needs until the screen is black.
const FADE: Duration = Duration::from_millis(100);
/// Enough for an arrival. Every server of this test generates its own world.
const VIEW_DISTANCE: NonZero<u8> = NonZero::new(4).unwrap();
/// Shorter than what makes the server give up on chunks that do not arrive.
const ARRIVAL_LIMIT: Duration = Duration::from_secs(8);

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
    /// Where servers reach each other.
    through: SocketAddr,
    /// The player of the last server that came there.
    talked_about: Mutex<Option<String>>,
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
        let through = TcpListener::bind((HOST, 0)).await?;
        let relay = Arc::new(Self {
            servers: Mutex::default(),
            control: control.local_addr()?,
            next_id: AtomicU64::new(0),
            connections: Mutex::default(),
            broken: AtomicBool::new(false),
            through: through.local_addr()?,
            talked_about: Mutex::default(),
        });
        let (answering, answering_cancel) = (relay.clone(), cancel.clone());
        tasks.spawn(async move {
            let accept = || answering_cancel.run_until_cancelled(control.accept());
            while let Some(Ok((request, _))) = accept().await {
                let _ = answering.answer(request).await;
            }
        });
        let (leading, cancel, leading_tasks) = (relay.clone(), cancel.clone(), tasks.clone());
        tasks.spawn(async move {
            while let Some(Ok((server, _))) = cancel.run_until_cancelled(through.accept()).await {
                let (relay, cancel) = (leading.clone(), cancel.clone());
                leading_tasks.spawn(async move {
                    let _ = cancel.run_until_cancelled(relay.lead(server)).await;
                });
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

    /// Leads a server to the one that its handshake names.
    async fn lead(&self, mut from: TcpStream) -> io::Result<()> {
        // Shorter than 128 bytes, so the length is a single byte
        let mut handshake = vec![from.read_u8().await?];
        handshake.resize(1 + usize::from(handshake[0]), 0);
        from.read_exact(&mut handshake[1..]).await?;
        let (named, end) = handshake.split_at(handshake.len() - 3);
        let port = u16::from_be_bytes([end[0], end[1]]);
        let about = named.rsplit(|byte| *byte == 0).next();
        *lock(&self.talked_about) = about.map(|id| String::from_utf8_lossy(id).into_owned());

        let server = lock(&self.servers).get(&port).copied();
        let mut to = TcpStream::connect(server.ok_or(io::ErrorKind::HostUnreachable)?).await?;
        // It is no player, so there is no address to tell
        to.write_all(b"\r\n\r\n\x00\r\nQUIT\n\x20\x00\x00\x00")
            .await?;
        to.write_all(&handshake).await?;
        tokio::io::copy_bidirectional(&mut from, &mut to).await?;
        Ok(())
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

/// A plugin that covers the way of players to another server.
struct Fade {
    /// Who sends a player, for the plugin of the other server.
    name: &'static str,
    keeps_everyone: AtomicBool,
    /// A server that stops in the last moment.
    stops: Mutex<Option<Arc<Server>>>,
    ready: Mutex<Option<(TransferWay, Instant)>>,
    arrived: Mutex<Option<TransferArrival>>,
}

impl EventRwHandler<PlayerTransferReadyEvent> for Fade {
    fn handle<'a>(
        &'a self,
        _server: &'a Arc<Server>,
        event: &'a mut PlayerTransferReadyEvent,
    ) -> BoxFuture<'a, ()> {
        *lock(&self.ready) = Some((event.way, Instant::now()));
        event.data.extend(self.name.as_bytes());
        event.cancelled = self.keeps_everyone.load(Ordering::Relaxed);
        let stopped = lock(&self.stops).take();
        if let Some(server) = stopped {
            server.stop();
        }
        Box::pin(tokio::time::sleep(FADE))
    }
}

impl EventRwHandler<PlayerTransferArriveEvent> for Fade {
    fn handle<'a>(
        &'a self,
        _server: &'a Arc<Server>,
        event: &'a mut PlayerTransferArriveEvent,
    ) -> BoxFuture<'a, ()> {
        *lock(&self.arrived) = Some(event.arrival.clone());
        Box::pin(std::future::ready(()))
    }
}

impl Fade {
    fn install(name: &'static str, server: &Server) -> Arc<Self> {
        let plugin = Arc::new(Self {
            name,
            keeps_everyone: AtomicBool::new(false),
            stops: Mutex::default(),
            ready: Mutex::default(),
            arrived: Mutex::default(),
        });
        let manager = &server.plugin_manager;
        manager.register_blocking::<PlayerTransferReadyEvent, _>(
            plugin.clone(),
            EventPriority::Normal,
            None,
        );
        manager.register_blocking::<PlayerTransferArriveEvent, _>(
            plugin.clone(),
            EventPriority::Normal,
            None,
        );
        plugin
    }

    /// Checks what plugins hear once the bot sees this server, after `from` sent them.
    async fn check_arrival(
        &self,
        from: &Self,
        bot: &mut HeadlessBot,
        shown: &mut Shown,
        way: TransferWay,
        came_back: bool,
    ) -> Result<(), String> {
        let since = Instant::now();
        let arrival = loop {
            let arrived = lock(&self.arrived).take();
            if let Some(arrival) = arrived {
                break arrival;
            }
            if since.elapsed() > ARRIVAL_LIMIT {
                return Err("Plugins do not hear of the arrival".to_owned());
            }
            if let Ok(packet) = timeout(TICK, bot.next_packet()).await {
                shown.receive(bot, &packet?).await?;
            }
        };
        let data = format!("{DATA}{}", from.name).into_bytes();
        if arrival.way == way && arrival.data == data && arrival.came_back == came_back {
            Ok(())
        } else {
            Err(format!("Plugins got {arrival:?} instead of {way:?}"))
        }
    }
}

/// What a client holds of the server it plays on.
#[derive(Default)]
struct Shown {
    entity_id: i32,
    entities: HashSet<i32>,
    chunks: HashSet<(i32, i32)>,
    effects: HashSet<i32>,
    /// The packets with which a plugin showed [`RAW`].
    raw: HashSet<i32>,
    has_menu: bool,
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
            id if id == COpenScreen::to_id(version) => self.has_menu = true,
            id if id == CCloseContainer::to_id(version) => self.has_menu = false,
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
            id if id == CBossEvent::to_id(version) && payload.get_uuid()? == RAW => {
                self.show_raw(id, payload.get_var_int()?.0 == 0);
            }
            id if id == CWaypoint::to_id(version) => {
                let is_shown = payload.get_var_int()?.0 == 0;
                if payload.get_bool()? && payload.get_uuid()? == RAW {
                    self.show_raw(id, is_shown);
                }
            }
            id if id == CPlayerInfoUpdate::to_id(version) => {
                let (_, count) = (payload.get_u8()?, payload.get_var_int()?.0);
                if count > 0 && payload.get_uuid()? == RAW {
                    self.show_raw(id, true);
                }
            }
            id if id == CRemovePlayerInfo::to_id(version)
                && payload.get_list(NetworkReadExt::get_uuid)?.contains(&RAW) =>
            {
                self.show_raw(CPlayerInfoUpdate::to_id(version), false);
            }
            _ => {}
        }
        Ok(())
    }

    fn show_raw(&mut self, packet: i32, is_shown: bool) {
        if is_shown {
            self.raw.insert(packet);
        } else {
            self.raw.remove(&packet);
        }
    }

    /// Handles a packet that needs no more than an answer.
    async fn receive(&mut self, bot: &mut HeadlessBot, packet: &RawPacket) -> Result<(), String> {
        self.apply(packet).map_err(|err| err.to_string())?;
        if packet.id == CChunkBatchEnd::to_id(CURRENT_MC_VERSION) {
            let chunks_per_tick = 64.0;
            bot.send_packet(&SChunkBatch { chunks_per_tick }).await?;
        }
        Ok(())
    }

    /// Plays until the client has its first position on another server.
    async fn follow(&mut self, bot: &mut HeadlessBot) -> Result<TransferWay, String> {
        // They walk on, because they do not know that they are leaving
        let start = bot.position;
        for step in 1..=WALKED_STEPS {
            let position = start.add_raw(f64::from(step) * 0.01, 0.0, 0.0);
            bot.move_to(position, true).await?;
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        let mut way = TransferWay::SameWorld;
        loop {
            let packet = bot.next_packet().await?;
            self.receive(bot, &packet).await?;
            match packet.id {
                id if id == CStartConfiguration::to_id(CURRENT_MC_VERSION) => {
                    bot.configure_again().await?;
                    return Ok(TransferWay::Configuration);
                }
                id if id == CLogin::to_id(CURRENT_MC_VERSION) => way = TransferWay::NewWorld,
                id if id == CPlayerPosition::to_id(CURRENT_MC_VERSION) => {
                    bot.confirm_position(&packet).await?;
                    if way == TransferWay::NewWorld {
                        bot.say_loaded().await?;
                    }
                    return Ok(way);
                }
                _ => {}
            }
        }
    }
}

/// Something that is open when a player leaves.
struct Menu;

impl ScreenHandlerFactory for Menu {
    fn create_screen_handler(
        &self,
        sync_id: u8,
        player_inventory: &Arc<PlayerInventory>,
        player: &dyn InventoryPlayer,
    ) -> Option<SharedScreenHandler> {
        let inventory = Arc::new(SimpleInventory::new(27));
        let handler = create_generic_9x3(sync_id, player_inventory, inventory, player);
        Some(Arc::new(Mutex::new(handler)))
    }

    fn get_display_name(&self) -> TextComponent {
        TextComponent::text("Menu")
    }
}

/// What is in front of a server.
#[derive(Clone, Copy)]
enum Front<'a> {
    #[cfg(target_os = "linux")]
    Nothing,
    Relay(&'a Arc<Relay>),
    /// The server only reaches the others through the relay as well.
    OnlyRelay(&'a Arc<Relay>),
    /// The bot takes its part.
    BungeeCord,
}

/// A server of the network and the port at which players reach it.
struct NetworkServer {
    server: Arc<Server>,
    plugin: Arc<Fade>,
    relay: Option<Arc<Relay>>,
    address: SocketAddr,
    _folder: tempfile::TempDir,
}

impl NetworkServer {
    async fn start(
        name: &'static str,
        front: Front<'_>,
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
        advanced_config.networking.java.view_distance = VIEW_DISTANCE;
        let seamless_transfer = &mut advanced_config.networking.java.seamless_transfer;
        seamless_transfer.enabled = true;
        SECRET.clone_into(&mut seamless_transfer.secret);
        let proxy = &mut advanced_config.networking.proxy;
        let relay = match front {
            #[cfg(target_os = "linux")]
            Front::Nothing => None,
            Front::Relay(relay) => Some(relay),
            Front::OnlyRelay(relay) => {
                seamless_transfer.through = relay.through.to_string();
                Some(relay)
            }
            Front::BungeeCord => {
                proxy.bungeecord.enabled = true;
                None
            }
        };
        proxy.haproxy.enabled = relay.is_some();
        proxy.enabled = proxy.haproxy.enabled || proxy.bungeecord.enabled;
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
        // Arrivals are not about how fast a server generates its world
        let center = spawn.to_block_pos().chunk_position();
        let radius = NonZeroI32::from(VIEW_DISTANCE).get();
        let chunks = (-radius..=radius)
            .flat_map(|x| (-radius..=radius).map(move |z| center.add_raw(x, z)))
            .map(|chunk| world.level.get_or_fetch_chunk(chunk, |_| ()));
        futures::future::join_all(chunks).await;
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
        let address = match relay {
            Some(relay) => {
                (relay.open(own_address, tasks, cancel).await).map_err(|err| err.to_string())?
            }
            None => own_address,
        };
        let plugin = Fade::install(name, &server);
        let (ticking, cancel) = (server.clone(), cancel.clone());
        tasks.spawn(async move {
            let mut ticks = tokio::time::interval(TICK);
            while cancel.run_until_cancelled(ticks.tick()).await.is_some() {
                ticking.tick();
            }
        });
        Ok(Self {
            server,
            plugin,
            relay: relay.cloned(),
            address,
            _folder: folder,
        })
    }

    /// Whether it only reaches the others through the relay.
    fn is_led(&self) -> bool {
        let java = &self.server.advanced_config.networking.java;
        !java.seamless_transfer.through.is_empty()
    }

    async fn join_with_bot(
        &self,
        version: JavaMinecraftVersion,
    ) -> Result<(HeadlessBot, Shown), String> {
        let mut bot = HeadlessBot::connect_with_version(self.address, NAME, version).await?;
        bot.say_loaded().await?;
        let player = self.bot()?;
        while !player.has_client_loaded() {
            tokio::time::sleep(TICK).await;
        }
        let shown = Shown {
            entity_id: player.entity_id(),
            ..Shown::default()
        };
        Ok((bot, shown))
    }

    fn has_bot(&self) -> bool {
        self.server.get_player_by_name(NAME).is_some()
    }

    fn bot(&self) -> Result<Arc<Player>, String> {
        let player = self.server.get_player_by_name(NAME);
        player.ok_or_else(|| "The bot is not there".to_owned())
    }

    /// The client must have nothing left of another server, and be able to go on here.
    async fn check_arrival(&self, bot: &mut HeadlessBot, shown: &mut Shown) -> Result<(), String> {
        let player = self.bot()?;
        if player.entity_id() != shown.entity_id {
            return Err("The client has another entity ID than the server".to_owned());
        }
        if !shown.effects.is_empty() {
            return Err("The client kept an effect of the other server".to_owned());
        }
        if !shown.raw.is_empty() {
            let kept = &shown.raw;
            return Err(format!("The client kept raw packets of a plugin: {kept:?}"));
        }
        if shown.has_menu {
            return Err("The client kept a menu of the other server".to_owned());
        }
        // All servers of this test count their entities together
        let world = player.world();
        let since = Instant::now();
        while let Some(id) =
            (shown.entities.iter()).find(|id| world.get_entity_by_id(**id).is_none())
        {
            if since.elapsed() > ARRIVAL_LIMIT {
                return Err(format!("The client kept entity {id} of the other server"));
            }
            // It can have died here just now
            if let Ok(packet) = timeout(TICK, bot.next_packet()).await {
                shown.receive(bot, &packet?).await?;
            }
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
            if timeout(ARRIVAL_LIMIT, arrives).await.is_err() {
                return Err("The bot cannot walk on the new server".to_owned());
            }
        }
        Ok(())
    }

    /// Changes the language of the game while it plays here. Which one it is now.
    async fn change_language(
        &self,
        bot: &mut HeadlessBot,
        shown: &mut Shown,
    ) -> Result<&'static str, String> {
        let player = self.bot()?;
        let settings = player.config.load_full();
        let locale = if settings.locale == "de_at" {
            "fr_ca"
        } else {
            "de_at"
        };
        bot.send_packet(&SClientInformationPlay {
            locale,
            view_distance: settings.view_distance.get() as i8,
            chat_mode: VarInt(0),
            chat_colors: settings.chat_colors,
            skin_parts: settings.skin_parts,
            main_hand: VarInt(1),
            text_filtering: settings.text_filtering,
            server_listing: settings.server_listing,
        })
        .await?;
        let since = Instant::now();
        while player.config.load().locale != locale {
            if since.elapsed() > ARRIVAL_LIMIT {
                return Err("The server does not hear of the new language".to_owned());
            }
            if let Ok(packet) = timeout(TICK, bot.next_packet()).await {
                shown.receive(bot, &packet?).await?;
            }
        }
        Ok(locale)
    }

    /// Waits until the player has left or stays.
    async fn send_bot_to(
        &self,
        to: &Self,
        new_connection: bool,
    ) -> Result<Result<TransferWay, TransferError>, String> {
        let player = self.bot()?;
        player.add_effect(Effect::new(&StatusEffect::SPEED, 600, 0));
        show_raw_packets(&player)?;
        (player.open_handled_screen(&Menu, None)).ok_or("The menu did not open")?;
        let request = TransferRequest {
            host: HOST.to_owned(),
            port: to.address.port(),
            data: DATA.into(),
            new_connection,
        };
        Ok(player.transfer_with(request).await)
    }

    /// Sends the player to `to` and checks what their client does. How long they were on neither
    /// server.
    async fn lead_bot_to(
        &self,
        to: &Self,
        bot: &mut HeadlessBot,
        shown: &mut Shown,
        expected: TransferWay,
    ) -> Result<Duration, String> {
        let id = self.bot()?.gameprofile.id.to_string();
        let ((sent, left), (way, arrived)) = tokio::join!(
            async { (self.send_bot_to(to, false).await, Instant::now()) },
            async { (shown.follow(bot).await, Instant::now()) },
        );
        let sent = sent?.map_err(|error| format!("The bot was not sent: {error:?}"))?;
        let (ready, since) = lock(&self.plugin.ready)
            .take()
            .ok_or("No plugin was asked")?;
        let way = way?;
        if [sent, ready, way] != [expected; 3] {
            return Err(format!(
                "Expected {expected:?}, but it was {sent:?}, {ready:?} and {way:?}"
            ));
        }
        let led = (self.relay.as_ref()).and_then(|relay| lock(&relay.talked_about).take());
        if led != self.is_led().then_some(id) {
            return Err(format!("The relay led a server because of {led:?}"));
        }
        if left.duration_since(since) < FADE {
            return Err("The bot left before the plugin let go".to_owned());
        }
        Ok(arrived.duration_since(left))
    }

    /// [`Self::lead_bot_to`] with everything that has to be right afterwards.
    async fn pass_bot_to(
        &self,
        to: &Self,
        bot: &mut HeadlessBot,
        shown: &mut Shown,
        way: TransferWay,
    ) -> Result<Duration, String> {
        let address = self.bot()?.client.address();
        // Games only say it again when somebody changes it
        let language = self.change_language(bot, shown).await?;
        let took = self.lead_bot_to(to, bot, shown, way).await?;
        if self.has_bot() {
            return Err("The bot is on two servers".to_owned());
        }
        if to.bot()?.client.address() != address {
            return Err("The new server has another address for the bot".to_owned());
        }
        let known = to.bot()?.config.load().locale.clone();
        if known != language {
            return Err(format!(
                "The new server speaks {known}, but the bot {language}"
            ));
        }
        to.check_arrival(bot, shown).await?;
        (to.plugin)
            .check_arrival(&self.plugin, bot, shown, way, false)
            .await?;
        Ok(took)
    }

    /// The same for a player who has to come back because `to` does not take them.
    async fn expect_return_from(
        &self,
        to: &Self,
        bot: &mut HeadlessBot,
        shown: &mut Shown,
    ) -> Result<(), String> {
        let way = TransferWay::SameWorld;
        self.lead_bot_to(to, bot, shown, way).await?;
        if !self.has_bot() || to.has_bot() {
            return Err("The bot did not come back".to_owned());
        }
        self.check_arrival(bot, shown).await?;
        (self.plugin)
            .check_arrival(&self.plugin, bot, shown, way, true)
            .await
    }
}

fn send_raw_packet<P: ClientPacket>(player: &Player, packet: &P) -> Result<(), String> {
    let client = player.client.java().ok_or("The bot is not a Java player")?;
    let packet = JavaClient::encode_packet(packet).map_err(|err| err.to_string())?;
    let (id, payload) = split_packet(&packet).ok_or("The packet has no ID")?;
    if !client.try_enqueue_raw_packet_direct(id, &payload) {
        return Err("A raw packet was not sent".to_owned());
    }
    Ok(())
}

/// Shows what plugins draw themselves, and lets the server clean it up.
fn show_raw_packets(player: &Player) -> Result<(), String> {
    let text = TextComponent::text("raw");
    let bossbar = BosseventAction::Add {
        title: text.clone(),
        health: 1.0,
        color: 0.into(),
        division: 0.into(),
        flags: 0,
    };
    let position = BlockPos::new(0, 64, 0);
    let entry = [PlayerInfo {
        uuid: RAW,
        actions: &[
            PlayerAction::AddPlayer {
                name: "Raw",
                properties: &[],
            },
            PlayerAction::UpdateDisplayName(Some(&text)),
        ],
    }];
    let flags = PlayerInfoFlags::ADD_PLAYER | PlayerInfoFlags::UPDATE_DISPLAY_NAME;
    send_raw_packet(player, &CTitleText::new(&text))?;
    send_raw_packet(player, &CGameEvent::new(GameEvent::RainLevelChange, 1.0))?;
    send_raw_packet(player, &CBossEvent::new(&RAW, bossbar))?;
    let waypoint = CWaypoint::add_position(RAW, WaypointIcon::default(), position);
    send_raw_packet(player, &waypoint)?;
    send_raw_packet(player, &CPlayerInfoUpdate::new(flags.bits(), &entry))
}

async fn stop(servers: &[NetworkServer], tasks: TaskTracker, cancel: CancellationToken) {
    // They still wait for players who could come back
    for server in servers {
        server.server.stop();
    }
    cancel.cancel();
    tasks.close();
    tasks.wait().await;
    for NetworkServer { server, .. } in servers {
        for player in server.get_all_players() {
            player.remove().await;
            server.remove_player(&player);
        }
        server.shutdown().await;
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
    let front = Front::Relay(&relay);
    let servers = [
        NetworkServer::start("the lobby", front, false, &tasks, &cancel).await?,
        NetworkServer::start("the game", Front::OnlyRelay(&relay), false, &tasks, &cancel).await?,
        NetworkServer::start("the hardcore game", front, true, &tasks, &cancel).await?,
    ];
    let transfers = run_transfers(&relay, &servers, summary_lines);
    let result = timeout(PACKET_TIMEOUT, transfers).await;
    stop(&servers, tasks, cancel).await;
    result.map_err(|_| "The seamless transfers took too long".to_owned())?
}

/// Sends a player to other servers on this machine with nothing in front of them, and in the end to
/// one that stops just then.
#[cfg(target_os = "linux")]
pub async fn run_same_machine_transfer_test(summary_lines: &mut Vec<String>) -> Result<(), String> {
    let tasks = TaskTracker::new();
    let cancel = CancellationToken::new();
    let servers = [
        NetworkServer::start("the lobby", Front::Nothing, false, &tasks, &cancel).await?,
        NetworkServer::start("the game", Front::Nothing, false, &tasks, &cancel).await?,
        NetworkServer::start("the hardcore game", Front::Nothing, true, &tasks, &cancel).await?,
    ];
    let transfers = async {
        let [lobby, game, hardcore] = &servers;
        let (mut bot, mut shown) = lobby.join_with_bot(CURRENT_MC_VERSION).await?;
        for (from, to, way) in [
            (lobby, game, TransferWay::SameWorld),
            (game, lobby, TransferWay::SameWorld),
            (lobby, hardcore, TransferWay::NewWorld),
            (hardcore, game, TransferWay::NewWorld),
        ] {
            let took = from.pass_bot_to(to, &mut bot, &mut shown, way).await?;
            summary_lines.push(format!(
                "[PASS] bot:same_machine_transfer {way:?} ({}ms)",
                took.as_millis()
            ));
        }
        *lock(&game.plugin.stops) = Some(lobby.server.clone());
        game.expect_return_from(lobby, &mut bot, &mut shown).await?;
        summary_lines.push("[PASS] bot:same_machine_transfer_comes_back".to_owned());
        Ok(())
    };
    let result = timeout(PACKET_TIMEOUT, transfers).await;
    stop(&servers, tasks, cancel).await;
    result.map_err(|_| "The transfers on one machine took too long".to_owned())?
}

/// How a server lets a player go who is behind a proxy.
#[derive(Debug, PartialEq, Eq)]
enum Request {
    TransferPacket,
    ToProxy(Vec<u8>),
}

/// Answers like `BungeeCord` until the server lets the player go.
async fn act_as_proxy(bot: &mut HeadlessBot) -> Result<Request, String> {
    loop {
        let packet = bot.next_packet().await?;
        if packet.id == CTransfer::to_id(CURRENT_MC_VERSION) {
            return Ok(Request::TransferPacket);
        }
        let mut message = &packet.payload[..];
        if packet.id != CCustomPayload::to_id(CURRENT_MC_VERSION)
            || !message
                .get_str_borrowed()
                .is_ok_and(|channel| channel == PROXY_CHANNEL)
        {
            continue;
        }
        let answer: &[u8] = match message {
            b"\0\x0aGetServers" => b"\0\x0clobby, arena",
            b"\0\x08ServerIP\0\x05lobby" => b"\0\x0910.0.0.10\x63\xdd",
            b"\0\x08ServerIP\0\x05arena" => b"\0\x0910.0.0.10\x63\xde",
            _ => return Ok(Request::ToProxy(message.to_vec())),
        };
        let data = &[message, answer].concat();
        let channel = PROXY_CHANNEL;
        bot.send_packet(&SCustomPayload { channel, data }).await?;
    }
}

/// Sends a player to a server that their proxy does not know, and then to one that it knows.
pub async fn run_proxy_switch_test(summary_lines: &mut Vec<String>) -> Result<(), String> {
    let tasks = TaskTracker::new();
    let cancel = CancellationToken::new();
    let servers =
        [NetworkServer::start("the lobby", Front::BungeeCord, false, &tasks, &cancel).await?];
    let transfers = async {
        let [lobby] = &servers;
        let connect = Request::ToProxy(b"\0\x07Connect\0\x05arena".to_vec());
        for (port, expected, way) in [
            (25567, Request::TransferPacket, TransferWay::NewConnection),
            (25566, connect, TransferWay::Configuration),
        ] {
            let request = TransferRequest {
                host: "10.0.0.10".to_owned(),
                port,
                data: Vec::new(),
                new_connection: false,
            };
            let (mut bot, _) = lobby.join_with_bot(CURRENT_MC_VERSION).await?;
            let player = lobby.bot()?;
            let sent = tokio::spawn(async move { player.transfer_with(request).await });
            let asked = act_as_proxy(&mut bot).await?;
            if asked != expected {
                return Err(format!("Expected {expected:?}, but it was {asked:?}"));
            }
            drop(bot);
            let sent = sent.await.map_err(|err| err.to_string())?;
            let ready = lock(&lobby.plugin.ready).take().map(|(way, _)| way);
            let keeps_connection = way != TransferWay::NewConnection;
            if !matches!(sent, Ok(sent) if sent == way) || ready != keeps_connection.then_some(way)
            {
                return Err(format!("Expected {way:?}, but it was {sent:?}, {ready:?}"));
            }
            while lobby.has_bot() {
                tokio::time::sleep(TICK).await;
            }
            summary_lines.push(format!("[PASS] bot:proxy_switch {way:?}"));
        }
        Ok(())
    };
    let result = timeout(PACKET_TIMEOUT, transfers).await;
    stop(&servers, tasks, cancel).await;
    result.map_err(|_| "The switches of a proxy took too long".to_owned())?
}

async fn run_transfers(
    relay: &Relay,
    [lobby, game, hardcore]: &[NetworkServer; 3],
    summary_lines: &mut Vec<String>,
) -> Result<(), String> {
    for version in OLDER_VERSIONS {
        let (mut bot, mut shown) = lobby.join_with_bot(version).await?;
        for (from, to, way) in [
            (lobby, game, TransferWay::SameWorld),
            (game, hardcore, TransferWay::NewWorld),
            (hardcore, lobby, TransferWay::NewWorld),
        ] {
            let took = from.pass_bot_to(to, &mut bot, &mut shown, way).await;
            let took = took.map_err(|err| format!("{version}: {err}"))?;
            summary_lines.push(format!(
                "[PASS] bot:seamless_transfer {version} {way:?} ({}ms)",
                took.as_millis()
            ));
        }
        drop(bot);
        while lobby.has_bot() {
            tokio::time::sleep(TICK).await;
        }
    }

    let (mut bot, mut shown) = lobby.join_with_bot(CURRENT_MC_VERSION).await?;
    for (from, to, way) in [
        (lobby, game, TransferWay::SameWorld),
        (game, lobby, TransferWay::SameWorld),
        (lobby, hardcore, TransferWay::NewWorld),
        (hardcore, game, TransferWay::NewWorld),
        (game, lobby, TransferWay::SameWorld),
        (lobby, game, TransferWay::SameWorld),
    ] {
        let took = from.pass_bot_to(to, &mut bot, &mut shown, way).await?;
        summary_lines.push(format!(
            "[PASS] bot:seamless_transfer {way:?} ({}ms)",
            took.as_millis()
        ));
    }

    // The bot is in the game now, and the lobby closes
    lobby.server.white_list.store(true, Ordering::Relaxed);
    let sent = game.send_bot_to(lobby, false).await?;
    if !matches!(sent, Err(TransferError::Refused(_))) {
        return Err(format!("A server refused the bot, but it was {sent:?}"));
    }
    // Without a plugin that asks for it, the player gets the reason
    let transfer = game.bot()?.transfer(HOST, lobby.address.port());
    if transfer
        .ok_or("The transfer did not start")?
        .finish()
        .await
        .is_some()
    {
        return Err("The bot was sent to a server that refused them".to_owned());
    }
    loop {
        let packet = bot.next_packet().await?;
        shown.receive(&mut bot, &packet).await?;
        if packet.id == CSystemChatMessage::to_id(CURRENT_MC_VERSION) {
            break;
        }
    }
    if !game.has_bot() || lobby.has_bot() {
        return Err("The bot did not stay after it was refused".to_owned());
    }
    lobby.server.white_list.store(false, Ordering::Relaxed);
    summary_lines.push("[PASS] bot:seamless_transfer_refused".to_owned());

    game.plugin.keeps_everyone.store(true, Ordering::Relaxed);
    let sent = game.send_bot_to(lobby, false).await?;
    if !matches!(sent, Err(TransferError::Cancelled)) || !game.has_bot() {
        return Err(format!("A plugin kept the bot, but it was {sent:?}"));
    }
    game.plugin.keeps_everyone.store(false, Ordering::Relaxed);
    summary_lines.push("[PASS] bot:seamless_transfer_cancelled".to_owned());

    relay.broken.store(true, Ordering::Relaxed);
    game.expect_return_from(lobby, &mut bot, &mut shown).await?;
    summary_lines.push("[PASS] bot:seamless_transfer_comes_back".to_owned());

    // Nobody knows what such a client shows
    let player = game.bot()?;
    send_raw_packet(&player, &CSetCamera::new(player.entity_id().into()))?;
    relay.broken.store(false, Ordering::Relaxed);
    let way = TransferWay::Configuration;
    game.lead_bot_to(lobby, &mut bot, &mut shown, way).await?;
    (lobby.plugin)
        .check_arrival(&game.plugin, &mut bot, &mut shown, way, false)
        .await?;
    summary_lines.push("[PASS] bot:seamless_transfer Configuration".to_owned());

    let mut follow_packet = async |new_connection| {
        let (sent, transfer) = tokio::join!(lobby.send_bot_to(game, new_connection), async {
            while bot.next_packet().await?.id != CTransfer::to_id(CURRENT_MC_VERSION) {}
            Ok::<_, String>(())
        });
        transfer?;
        sent
    };
    let sent = follow_packet(true).await?;
    if !matches!(sent, Ok(TransferWay::NewConnection)) {
        return Err(format!("The bot was to connect again, but it was {sent:?}"));
    }
    summary_lines.push("[PASS] bot:seamless_transfer NewConnection".to_owned());

    // A relay that forgot the connection leaves only the transfer packet
    lock(&relay.connections).clear();
    follow_packet(false)
        .await?
        .map_err(|error| format!("The bot was not sent: {error:?}"))?;
    summary_lines.push("[PASS] bot:seamless_transfer_without_relay".to_owned());
    Ok(())
}
