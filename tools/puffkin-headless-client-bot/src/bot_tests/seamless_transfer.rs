use std::{
    collections::HashMap,
    io,
    net::{IpAddr, SocketAddr},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use base64::prelude::*;
use puffkin_core::{data::VanillaData, server::Server};
use puffkin_data::packet::CURRENT_MC_VERSION;
use puffkin_protocol::{
    java::client::{config::CTransfer, play::CSystemChatMessage},
    packet::MultiVersionJavaPacket,
};
use serde_json::Value;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    sync::oneshot,
    time::timeout,
};
use tokio_util::{sync::CancellationToken, task::TaskTracker};

use crate::{
    bot::{HeadlessBot, PACKET_TIMEOUT},
    harness,
};

const SECRET: &str = "only the servers of this test know it";
const HOST: &str = "127.0.0.1";
const NAME: &str = "TransferBot";
const TICK: Duration = Duration::from_millis(50);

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

/// A server of the network and the port at which players reach it.
struct NetworkServer {
    server: Arc<Server>,
    address: SocketAddr,
    _folder: tempfile::TempDir,
}

impl NetworkServer {
    async fn start(
        relay: &Arc<Relay>,
        tasks: &TaskTracker,
        cancel: &CancellationToken,
    ) -> Result<Self, String> {
        let folder = tempfile::tempdir().map_err(|err| err.to_string())?;
        let (basic_config, mut advanced_config) = harness::test_configs(&folder);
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

    /// Whether the player arrives at `to`, which is only the case after they left here.
    async fn send_bot_to(&self, to: &Self) -> Result<bool, String> {
        let player = self
            .server
            .get_player_by_name(NAME)
            .ok_or("The bot is not there")?;
        let transfer = player
            .transfer(HOST, to.address.port())
            .ok_or("The transfer did not start")?;
        Ok(transfer.finish().await.is_some())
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
    let lobby = NetworkServer::start(&relay, &tasks, &cancel).await?;
    let game = NetworkServer::start(&relay, &tasks, &cancel).await?;

    let result = timeout(
        PACKET_TIMEOUT,
        run_transfers(&relay, &lobby, &game, summary_lines),
    )
    .await
    .unwrap_or_else(|_| Err("The seamless transfers took too long".to_owned()));

    // They still wait for players who could come back
    lobby.server.stop();
    game.server.stop();
    cancel.cancel();
    tasks.close();
    tasks.wait().await;
    for server in [&lobby.server, &game.server] {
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
    summary_lines: &mut Vec<String>,
) -> Result<(), String> {
    let mut bot = HeadlessBot::connect_and_join(lobby.address, NAME).await?;
    let own_address = lobby
        .server
        .get_player_by_name(NAME)
        .map(|player| player.client.address())
        .ok_or("The bot did not join")?;

    for (from, to) in [(lobby, game), (game, lobby), (lobby, game)] {
        let start = Instant::now();
        let (sent, arrived) = tokio::join!(from.send_bot_to(to), bot.configure_again());
        if !sent? {
            return Err("The bot was not sent".to_owned());
        }
        arrived?;
        let took = start.elapsed();
        if from.has_bot() || !to.has_bot() {
            return Err("The bot is on the wrong server".to_owned());
        }
        let player = to
            .server
            .get_player_by_name(NAME)
            .ok_or("The bot did not arrive")?;
        if player.client.address() != own_address {
            return Err("The new server has another address for the bot".to_owned());
        }
        summary_lines.push(format!(
            "[PASS] bot:seamless_transfer ({}ms)",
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
    let (sent, back) = tokio::join!(game.send_bot_to(lobby), bot.configure_again());
    if !sent? {
        return Err("The bot was not sent".to_owned());
    }
    back?;
    if !game.has_bot() || lobby.has_bot() {
        return Err("The bot did not come back".to_owned());
    }
    summary_lines.push("[PASS] bot:seamless_transfer_comes_back".to_owned());

    // A relay that forgot the connection leaves only the transfer packet
    lock(&relay.connections).clear();
    let (sent, transfer) = tokio::join!(game.send_bot_to(lobby), async {
        bot.start_configuration().await?;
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
