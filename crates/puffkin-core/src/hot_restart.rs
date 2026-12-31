//! Restarts the server without disconnecting Java players.
//!
//! The process stops ticking, saves, writes a [`Handover`] to an anonymous file and replaces
//! itself with the installed executable (`execve`). Its TCP sockets stay open meanwhile. The new
//! process reads the hand-over, starts as usual and lets the players continue where they were.
//! The process ID stays the same, so containers and service managers see no restart.

use std::convert::Infallible;
use std::fs::File;
use std::io::{self, BufReader, BufWriter, Seek, Write};
use std::net::SocketAddr;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, SystemTime};

use puffkin_data::packet::CURRENT_MC_VERSION;
use puffkin_nbt::deserializer::{NbtReadHelperJava, NbtStreamReader};
use puffkin_nbt::tag::NbtTag;
use puffkin_protocol::java::client::config::CUpdateTags;
use puffkin_protocol::{ConnectionState, Property};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Notify;
use tokio_util::task::TaskTracker;
use tracing::{error, info, warn};
use uuid::Uuid;

use crate::entity::{Entity, player::Player};
use crate::net::java::{
    JavaClient,
    client_packs::{ClientPack, PackChanges},
    hand_over::{HandedConnection, PlaySession},
    login::pre_login,
    pending::PendingConnection,
};
use crate::net::{GameProfile, PacketRateLimiter, PlayerConfig};
use crate::server::Server;
use crate::{play_java_connection, serve_java_connection, stop_server};

/// Version of the [`Handover`] layout. Raise it whenever a type in it changes: a server only
/// hands over to an executable with the same version. New fields with a default are fine.
const HANDOVER_VERSION: u32 = 1;
/// Names the descriptor of the hand-over file to the next process.
const HANDOVER_VAR: &str = "PUFFKIN_HOT_RESTART_FD";
/// Makes an executable print its hand-over version and exit.
const PROBE_VAR: &str = "PUFFKIN_HOT_RESTART_PROBE";
const PROBE_TIMEOUT: Duration = Duration::from_secs(10);
/// Tells a process that the previous one replaced itself because its tick hung.
const HANG_VAR: &str = "PUFFKIN_RESTARTED_AFTER_HANG";

static EXECUTABLE: OnceLock<PathBuf> = OnceLock::new();
/// The terminal as it was before the console changed it.
static TERMINAL: OnceLock<libc::termios> = OnceLock::new();
static RECEIVED: Mutex<Option<Handover>> = Mutex::new(None);
static SIGNALLED: Notify = Notify::const_new();
static PREPARING: AtomicBool = AtomicBool::new(false);
static ACCEPTED: AtomicBool = AtomicBool::new(false);
static TICK_HANGS: AtomicBool = AtomicBool::new(false);

#[expect(
    clippy::unsafe_derive_deserialize,
    reason = "only read from the file that the previous process left"
)]
#[derive(Serialize, Deserialize)]
struct Handover {
    /// The Java listener and the address it was configured with.
    listener: Option<(i32, SocketAddr)>,
    next_entity_id: i32,
    /// See [`configuration_fingerprint`].
    configuration: String,
    paused_at: SystemTime,
    players: Vec<HandedPlayer>,
}

#[derive(Serialize, Deserialize)]
struct HandedPlayer {
    id: Uuid,
    name: String,
    properties: Vec<Property>,
    config: PlayerConfig,
    connection: HandedSocket,
    session: Option<Box<PlaySession>>,
}

#[derive(Serialize, Deserialize)]
struct HandedSocket {
    socket: i32,
    #[serde(flatten)]
    connection: HandedConnection,
}

#[derive(thiserror::Error, Debug)]
pub enum HotRestartError {
    #[error("this server does not own its process")]
    Embedded,
    #[error("the server is already stopping or restarting")]
    Busy,
    #[error("{0} does not support it; stop and start the server instead")]
    Unsupported(PathBuf),
    #[error("{0} could not be checked: {1}")]
    Check(PathBuf, String),
    #[error("saving failed: {0}")]
    Save(String),
}

/// Reads what the previous process left for this one. Call it first in `main`. `false` means this
/// process only had to tell its hand-over version and should exit.
#[must_use]
#[expect(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "runs before logging is initialized"
)]
pub fn init() -> bool {
    if std::env::var_os(PROBE_VAR).is_some() {
        println!("{}", probe_answer());
        return false;
    }
    if let Some(executable) = executable_path() {
        let _ = EXECUTABLE.set(executable);
    }
    if let Some(terminal) = terminal_mode() {
        let _ = TERMINAL.set(terminal);
    }
    if let Some(descriptor) = std::env::var(HANDOVER_VAR)
        .ok()
        .and_then(|descriptor| descriptor.parse().ok())
    {
        match Handover::read(descriptor) {
            Ok(handover) => {
                Entity::continue_ids(handover.next_entity_id);
                *RECEIVED.lock().unwrap_or_else(PoisonError::into_inner) = Some(handover);
            }
            Err(err) => eprintln!("Failed to take over the connected players: {err}"),
        }
    }
    true
}

fn probe_answer() -> String {
    format!("puffkin hot restart {HANDOVER_VERSION}")
}

/// The path this process was started with. A symlink stays unresolved because an update may
/// point it to another file.
fn executable_path() -> Option<PathBuf> {
    let invoked = PathBuf::from(std::env::args_os().next()?);
    if invoked.components().count() > 1 {
        std::path::absolute(invoked).ok()
    } else {
        std::env::current_exe().ok()
    }
}

/// What starts after a hot restart, or nothing if this server does not own its process.
#[must_use]
pub fn executable() -> Option<&'static Path> {
    EXECUTABLE.get().map(PathBuf::as_path)
}

fn terminal_mode() -> Option<libc::termios> {
    let mut mode = std::mem::MaybeUninit::uninit();
    // SAFETY: `mode` is valid for writes, and `tcgetattr` fills it when it returns 0.
    unsafe {
        (libc::tcgetattr(libc::STDIN_FILENO, mode.as_mut_ptr()) == 0).then(|| mode.assume_init())
    }
}

/// Asks for a hot restart from a signal handler. It waits until the server has started.
pub fn signal() {
    SIGNALLED.notify_one();
}

/// Ends the process normally instead of replacing it, for a stop signal during a hot restart.
pub fn cancel() {
    ACCEPTED.store(false, Ordering::Release);
}

pub(crate) fn is_accepted() -> bool {
    ACCEPTED.load(Ordering::Acquire)
}

pub(crate) async fn handle_signals(server: Arc<Server>) {
    loop {
        tokio::select! {
            () = SIGNALLED.notified() => {}
            () = server.stop_token.cancelled() => return,
        }
        info!("Received SIGUSR2; restarting...");
        if let Err(err) = request(&server).await {
            error!("Hot restart failed, the server keeps running: {err}");
        }
    }
}

/// Checks that the installed executable can take over, saves everything so the pause gets short,
/// then stops this server. [`crate::PuffkinServer::start`] hands over at the end.
pub async fn request(server: &Arc<Server>) -> Result<(), HotRestartError> {
    let executable = EXECUTABLE.get().ok_or(HotRestartError::Embedded)?;
    if server.stop_token.is_cancelled() || PREPARING.swap(true, Ordering::AcqRel) {
        return Err(HotRestartError::Busy);
    }
    let result = prepare(server, executable).await;
    PREPARING.store(false, Ordering::Release);
    result?;
    if server.stop_token.is_cancelled() {
        return Err(HotRestartError::Busy);
    }
    ACCEPTED.store(true, Ordering::Release);
    stop_server();
    Ok(())
}

/// Accepts a hot restart of a server whose tick hangs. The caller has to stop the server.
pub async fn accept_despite_hang() -> Result<(), HotRestartError> {
    probe(EXECUTABLE.get().ok_or(HotRestartError::Embedded)?).await?;
    TICK_HANGS.store(true, Ordering::Release);
    ACCEPTED.store(true, Ordering::Release);
    Ok(())
}

/// Replaces this process at once, without saving or its players. Only returns if that failed.
pub fn start_over() -> io::Error {
    TICK_HANGS.store(true, Ordering::Release);
    let Err(err) = replace_process(None);
    err
}

/// Whether the previous process replaced itself because its tick hung.
#[must_use]
pub fn follows_hang() -> bool {
    std::env::var_os(HANG_VAR).is_some()
}

async fn prepare(server: &Server, executable: &Path) -> Result<(), HotRestartError> {
    probe(executable).await?;
    server.save_all().await.map_err(HotRestartError::Save)
}

/// Checks that the installed executable can take over.
async fn probe(executable: &Path) -> Result<(), HotRestartError> {
    let failed = |err: String| HotRestartError::Check(executable.to_path_buf(), err);
    // Executables without hot restarts ignore the variable and print their help.
    let mut probe = Command::new(executable);
    probe.arg("--help").env(PROBE_VAR, "1");
    let probe = tokio::task::spawn_blocking(move || probe.output());
    let output = tokio::time::timeout(PROBE_TIMEOUT, probe)
        .await
        .map_err(|err| failed(err.to_string()))?
        .map_err(|err| failed(err.to_string()))?
        .map_err(|err| failed(err.to_string()))?;
    if String::from_utf8_lossy(&output.stdout).trim() != probe_answer() {
        return Err(HotRestartError::Unsupported(executable.to_path_buf()));
    }
    Ok(())
}

/// Identifies what clients only learn during the configuration phase. They can stay in the world
/// if it is the same in the next process.
fn configuration_fingerprint(server: &Server) -> String {
    let mut hash = Sha256::new();
    hash.update(CURRENT_MC_VERSION.to_string());
    hash.update([
        u8::from(server.basic_config.hardcore),
        u8::from(server.advanced_config.networking.java.online_mode),
    ]);
    let resource_pack = &server.advanced_config.resource_pack.java;
    hash.update(serde_json::to_vec(resource_pack).unwrap_or_default());
    for world in server.worlds.load().iter() {
        hash.update(world.dimension.minecraft_name);
        hash.update(world.world_key());
        hash.update(world.level.seed.0.to_le_bytes());
    }
    for feature in server.get_enabled_features() {
        hash_bytes(&mut hash, feature.as_bytes());
    }
    // Datapack registries are in another order in every process, which clients do not notice.
    let synced = server.datapack_manager.synced_registries();
    let mut registries: Vec<_> = synced.registries().iter().collect();
    registries.sort_unstable_by(|a, b| a.registry_id.cmp(&b.registry_id));
    for registry in registries {
        hash_bytes(&mut hash, registry.registry_id.as_bytes());
        for entry in &registry.registry_entries {
            hash_bytes(&mut hash, entry.entry_id.as_bytes());
            if let Some(data) = &entry.data {
                hash_nbt_bytes(&mut hash, data);
            }
        }
    }
    let tags = puffkin_data::loaded_tags::snapshot();
    if let Ok(tags) = JavaClient::encode_packet(&CUpdateTags::new(&tags)) {
        hash.update(tags);
    }
    hex::encode(hash.finalize())
}

fn hash_bytes(hash: &mut Sha256, bytes: &[u8]) {
    hash.update(bytes.len().to_le_bytes());
    hash.update(bytes);
}

/// Hashes unnamed NBT by content: compounds are serialized in another order in every process.
fn hash_nbt_bytes(hash: &mut Sha256, bytes: &[u8]) {
    let mut reader = NbtReadHelperJava::new(NbtStreamReader(io::Cursor::new(bytes)));
    match NbtTag::deserialize(&mut reader) {
        Ok(tag) => hash_nbt(hash, &tag),
        Err(_) => hash_bytes(hash, bytes),
    }
}

fn hash_nbt(hash: &mut Sha256, tag: &NbtTag) {
    hash.update([tag.get_type_id()]);
    match tag {
        NbtTag::Compound(compound) => {
            let mut children: Vec<_> = compound.child_tags.iter().collect();
            children.sort_unstable_by_key(|(name, _)| *name);
            hash.update(children.len().to_le_bytes());
            for (name, child) in children {
                hash_bytes(hash, name.as_bytes());
                hash_nbt(hash, child);
            }
        }
        NbtTag::List(children) => {
            hash.update(children.len().to_le_bytes());
            for child in children {
                hash_nbt(hash, child);
            }
        }
        value => hash_bytes(hash, value.to_string().as_bytes()),
    }
}

/// The players on their way to the next process.
pub(crate) struct Departure {
    configuration: String,
    paused_at: SystemTime,
    players: Vec<(Arc<Player>, Option<Box<PlaySession>>)>,
}

impl Departure {
    /// Detaches every Java player that can continue. The others stay for the shutdown to kick.
    pub(crate) async fn begin(server: &Server) -> Self {
        // A packet handled after its player was detached would be lost.
        server.ticker_stopped.cancelled().await;
        let paused_at = SystemTime::now();
        let mut players = Vec::new();
        for player in server.get_all_players() {
            if player
                .client
                .java()
                .is_some_and(|client| client.version.load() == CURRENT_MC_VERSION)
            {
                let session = player.leave_for_hot_restart(server).map(Box::new);
                players.push((player, session));
            }
        }
        // Afterwards, so no player sees another one leave.
        players.retain(|(player, _)| {
            let client = player.client.java();
            client.is_some_and(|client| client.socket.is_some() && client.detach())
        });
        Self {
            configuration: configuration_fingerprint(server),
            paused_at,
            players,
        }
    }

    /// Replaces this process. Only returns if that failed or the restart was cancelled.
    pub(crate) fn finish(self, listener: Option<(&TcpListener, SocketAddr)>) {
        let players = self
            .players
            .into_iter()
            .filter_map(|(player, session)| HandedPlayer::new(&player, session))
            .collect::<Vec<_>>();
        if !is_accepted() {
            return;
        }
        info!("Handing {} player(s) to the new process", players.len());
        let handover = Handover {
            listener: listener.map(|(listener, address)| (listener.as_raw_fd(), address)),
            next_entity_id: Entity::reserve_ids(0),
            configuration: self.configuration,
            paused_at: self.paused_at,
            players,
        };
        let Err(err) = handover.send();
        error!("Failed to start the new process: {err}");
        crate::SERVER_EXIT_CODE.store(1, Ordering::Release);
    }
}

impl HandedPlayer {
    fn new(player: &Player, mut session: Option<Box<PlaySession>>) -> Option<Self> {
        let connection = HandedSocket::take_from(player.client.java()?)?;
        if let Some(session) = &mut session {
            player.finish_play_session(session);
        }
        Some(Self {
            id: player.gameprofile.id,
            name: player.gameprofile.name.clone(),
            properties: player.gameprofile.properties.load().to_vec(),
            config: player.config.load().as_ref().clone(),
            connection,
            session,
        })
    }
}

impl HandedSocket {
    fn take_from(client: &JavaClient) -> Option<Self> {
        let (reader, writer, connection) = client.take_connection()?;
        // Dropping the halves would shut the socket down.
        std::mem::forget((reader, writer));
        Some(Self {
            socket: client.socket?,
            connection,
        })
    }
}

/// Continues a connection that the previous process left to this one.
fn resume_connection(
    handed: HandedSocket,
    id: u64,
    limiter: PacketRateLimiter,
    server: &Arc<Server>,
) -> Result<PendingConnection, String> {
    // SAFETY: the previous process left this descriptor to this one, and `handed` is used up.
    let socket = unsafe { OwnedFd::from_raw_fd(handed.socket) };
    let stream =
        TcpStream::from_std(std::net::TcpStream::from(socket)).map_err(|err| err.to_string())?;
    let address = handed.connection.address();
    let weak = Arc::downgrade(server);
    let mut pending = PendingConnection::new(stream, address, id, limiter, weak);
    pending.restore(handed.connection, server)?;
    pending.connection_state.store(ConnectionState::Play);
    Ok(pending)
}

impl Handover {
    fn send(&self) -> io::Result<Infallible> {
        // SAFETY: the name is a valid C string.
        let descriptor =
            unsafe { libc::memfd_create(c"puffkin-hot-restart".as_ptr(), libc::MFD_CLOEXEC) };
        if descriptor < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `memfd_create` just returned this descriptor and nothing else owns it.
        let file = File::from(unsafe { OwnedFd::from_raw_fd(descriptor) });
        let mut writer = BufWriter::new(&file);
        serde_json::to_writer(&mut writer, self)?;
        writer.flush()?;
        drop(writer);
        (&file).rewind()?;

        for descriptor in self.descriptors().chain([file.as_raw_fd()]) {
            set_close_on_exec(descriptor, false)?;
        }
        replace_process(Some(&file))
    }

    fn read(descriptor: i32) -> io::Result<Self> {
        // Fails if the descriptor is not open, so nothing foreign is adopted below.
        set_close_on_exec(descriptor, true)?;
        // SAFETY: the previous process left this descriptor to this one, which owns it alone.
        let file = File::from(unsafe { OwnedFd::from_raw_fd(descriptor) });
        let handover: Self = serde_json::from_reader(BufReader::new(file))?;
        for descriptor in handover.descriptors() {
            set_close_on_exec(descriptor, true)?;
        }
        Ok(handover)
    }

    fn descriptors(&self) -> impl Iterator<Item = i32> {
        let sockets = self.players.iter().map(|player| player.connection.socket);
        sockets.chain(self.listener.map(|(descriptor, _)| descriptor))
    }
}

fn replace_process(handover: Option<&File>) -> io::Result<Infallible> {
    let executable = EXECUTABLE.get().ok_or(io::ErrorKind::NotFound)?;
    // Changing the terminal from the background would stop the process.
    // SAFETY: `terminal` was filled by `tcgetattr`, the other calls have no memory effects.
    unsafe {
        if let Some(terminal) = TERMINAL.get()
            && libc::tcgetpgrp(libc::STDIN_FILENO) == libc::getpgrp()
        {
            libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, terminal);
        }
    }
    // Otherwise another SIGUSR2 ends the new process until it handles the signal.
    // SAFETY: ignoring a signal installs no handler.
    unsafe { libc::signal(libc::SIGUSR2, libc::SIG_IGN) };

    let mut command = Command::new(executable);
    command
        .args(
            std::env::args_os()
                .skip(1)
                .filter(|argument| argument != "--force-upgrade" && argument != "--forceUpgrade"),
        )
        // This process can have both from the one before it.
        .env_remove(HANDOVER_VAR)
        .env_remove(HANG_VAR);
    if let Some(file) = handover {
        command.env(HANDOVER_VAR, file.as_raw_fd().to_string());
    }
    if TICK_HANGS.load(Ordering::Acquire) {
        command.env(HANG_VAR, "1");
    }
    Err(command.exec())
}

fn set_close_on_exec(descriptor: i32, close: bool) -> io::Result<()> {
    let flags = if close { libc::FD_CLOEXEC } else { 0 };
    // SAFETY: `fcntl` has no memory effects and reports an invalid descriptor as an error.
    if unsafe { libc::fcntl(descriptor, libc::F_SETFD, flags) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// The previous process's listener, if it was configured with the same address. New players wait
/// in its queue during the restart instead of being refused.
pub(crate) fn take_listener(address: SocketAddr) -> Option<TcpListener> {
    let (descriptor, previous) = RECEIVED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_mut()?
        .listener
        .take()?;
    // SAFETY: the previous process left this descriptor to this one, and `take` hands it out once.
    let listener = std::net::TcpListener::from(unsafe { OwnedFd::from_raw_fd(descriptor) });
    if previous != address {
        return None;
    }
    TcpListener::from_std(listener)
        .inspect_err(|err| warn!("Failed to take over the Java listener: {err}"))
        .ok()
}

/// Continues the connections the previous process left.
pub(crate) fn resume_players(server: &Arc<Server>, tasks: &TaskTracker, next_client_id: &mut u64) {
    let received = RECEIVED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take();
    let Some(handover) = received else {
        return;
    };
    if let Some((descriptor, _)) = handover.listener {
        // Java networking is disabled now, so `take_listener` was not called.
        // SAFETY: the previous process left this descriptor to this one, and nothing took it.
        drop(unsafe { OwnedFd::from_raw_fd(descriptor) });
    }
    let pause = handover.paused_at.elapsed().unwrap_or_default();
    info!(
        "Hot restart paused {} player(s) for {:.1}s",
        handover.players.len(),
        pause.as_secs_f32()
    );
    let same_configuration = handover.configuration == configuration_fingerprint(server);
    if !same_configuration {
        info!(
            "Registries, tags, worlds or resource pack settings changed; players load the world again"
        );
    }
    for mut player in handover.players {
        if !same_configuration {
            player.session = None;
        }
        let id = *next_client_id;
        *next_client_id += 1;
        let limiter =
            PacketRateLimiter::from_config(&server.advanced_config.networking.java.packet_limiter)
                .with_backlog(pause);
        let name = player.name.clone();
        let pending = match resume_connection(player.connection, id, limiter, server) {
            Ok(pending) => pending,
            Err(err) => {
                warn!("Failed to resume the connection of {name}: {err}");
                continue;
            }
        };
        let profile = GameProfile {
            id: player.id,
            name: player.name,
            properties: Arc::new(player.properties).into(),
            profile_actions: None,
        };
        tasks.spawn(resume_player(
            server.clone(),
            pending,
            profile,
            player.config,
            player.session,
        ));
    }
}

async fn resume_player(
    server: Arc<Server>,
    mut pending: PendingConnection,
    profile: GameProfile,
    config: PlayerConfig,
    mut session: Option<Box<PlaySession>>,
) {
    // Plugins load a player's data in this event, and this process has not fired it yet.
    if let Err(reason) = pre_login(&server, &profile, pending.address).await {
        pending.kick(reason).await;
        return;
    }
    let resource_packs = server
        .java_resource_packs(
            CURRENT_MC_VERSION,
            &pending.server_address,
            pending.server_port,
        )
        .await;
    let mut packs = pending.resource_packs.clone();
    let PackChanges { push, pop } =
        PackChanges::apply(&mut packs, &resource_packs.packs, ClientPack::was_sent);
    if session.is_some() && !(push.is_empty() && pop.is_empty()) {
        info!(
            "The resource packs changed; {} loads the world again",
            profile.name
        );
        session = None;
    }
    if session.is_some() {
        pending.resource_packs = packs;
        pending.resumed = session;
        play_java_connection(server, pending, profile, config).await;
        return;
    }
    pending.gameprofile = Some(profile);
    pending.config = Some(config);
    let configuring = async {
        pending.start_configuration().await && pending.configure_again(&server).await.is_none()
    };
    tokio::select! {
        started = configuring => if !started { return },
        () = server.stop_token.cancelled() => return,
    }
    serve_java_connection(server, pending).await;
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;
    use std::os::fd::IntoRawFd;

    use puffkin_nbt::{Nbt, compound::NbtCompound};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::*;
    use crate::net::java::login::tests::encrypting_server;

    /// The old process must not close the socket.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_handed_socket_stays_open() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = encrypting_server(&folder).await?;
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let mut stream = TcpStream::connect(listener.local_addr()?).await?;
        let (accepted, address) = listener.accept().await?;
        let limiter = || PacketRateLimiter::new(false, 0.0, 0.0);
        let pending =
            PendingConnection::new(accepted, address, 0, limiter(), Arc::downgrade(&server));
        let profile = GameProfile {
            id: Uuid::nil(),
            name: "Steve".to_string(),
            properties: arc_swap::ArcSwap::default(),
            profile_actions: None,
        };
        let mut client = JavaClient::from_pending(pending, profile, PlayerConfig::default());
        client.start_outgoing_packet_task();
        assert!(client.detach());
        client.await_tasks().await;
        let handed = HandedSocket::take_from(&client).ok_or("no connection")?;
        drop(client);

        let mut handed: HandedSocket = serde_json::from_slice(&serde_json::to_vec(&handed)?)?;
        // This process's runtime already knows the old descriptor, unlike a new process's.
        // SAFETY: `take_from` left the socket open without an owner.
        let socket = unsafe { OwnedFd::from_raw_fd(handed.socket) };
        handed.socket = socket.try_clone()?.into_raw_fd();
        drop(socket);
        let mut resumed = resume_connection(handed, 1, limiter(), &server)?;
        stream.write_all(&[2, 0x2A, 7]).await?;
        let packet = resumed.get_packet().await.ok_or("no packet")?;
        assert_eq!((packet.id, &packet.payload[..]), (0x2A, &[7][..]));
        resumed
            .network_writer
            .write_packet(vec![0x2A, 8].into())
            .await?;
        resumed.network_writer.flush().await?;
        drop(resumed);
        let mut received = Vec::new();
        stream.read_to_end(&mut received).await?;
        assert_eq!(received, [2, 0x2A, 8]);
        Ok(())
    }

    #[test]
    fn registry_entries_are_compared_by_content() {
        fn fingerprint(names: impl Iterator<Item = i32>, last: i32) -> Vec<u8> {
            let mut effects = NbtCompound::new();
            for name in names {
                effects.put_int(&name.to_string(), name);
            }
            effects.put_int("last", last);
            let mut entry = NbtCompound::new();
            entry.put("effects", NbtTag::List(vec![NbtTag::Compound(effects)]));
            let mut hash = Sha256::new();
            hash_nbt_bytes(&mut hash, &Nbt::from(entry).write_unnamed());
            hash.finalize().to_vec()
        }

        assert_eq!(fingerprint(0..32, 1), fingerprint((0..32).rev(), 1));
        assert_ne!(fingerprint(0..32, 1), fingerprint(0..32, 2));
    }
}
