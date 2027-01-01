//! Carries the shared voice channels of plugins between the servers of a network.
//!
//! Every server sends to the others itself, and nobody passes on what they get. So a voice cannot
//! go in circles, and two servers that name each other do not need to agree on one connection.
//! Nothing waits for an answer: what can get lost is repeated, and ends without news.

use std::{
    collections::HashSet,
    future,
    io::{self, ErrorKind},
    net::{IpAddr, SocketAddr},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use puffkin_config::SharedVoiceConfig;
use puffkin_protocol::voice_chat::{
    datagram::ClientboundVoice,
    shared::{NetworkSecret, Sealer, SharedMember, SharedPacket},
};
use tokio::{
    net::{UdpSocket, lookup_host},
    sync::Notify,
    time::{self, MissedTickBehavior},
};
use tracing::{debug, info, warn};
use uuid::Uuid;

use self::peers::{Arrival, Peers, REPEAT};
use super::{MAX_DATAGRAM_SIZE, VoiceChat, binding::bind, send_sound, send_state};
use crate::server::Server;

mod peers;

/// How long changes are collected. Nobody notices it, and a team that joins is one packet.
const COLLECT_TIME: Duration = Duration::from_millis(50);
/// How often to look where the servers are, as a container can get another address.
const LOOKUP_INTERVAL: Duration = Duration::from_secs(30);
/// How many different addresses can cause a warning about the secret.
const MAX_WARNINGS: usize = 100;

pub(super) struct SharedChannels {
    pub secret: Arc<NetworkSecret>,
    sealer: Sealer,
    pub socket: UdpSocket,
    /// Whether the socket reaches IPv4 addresses in the form of IPv6 ones.
    is_ipv6: bool,
    peers: Mutex<Peers>,
    /// Wakes the task for what the registry has to tell the other servers.
    pub changed: Arc<Notify>,
}

impl SharedChannels {
    pub fn bind(config: &SharedVoiceConfig) -> io::Result<Self> {
        let secret = Arc::new(NetworkSecret::new(&config.secret));
        let sealer = Sealer::new(&secret).ok_or(ErrorKind::Unsupported)?;
        let socket = bind(config.address)?;
        let address = socket.local_addr()?;
        info!("Voice channels are shared on {address} (UDP)");
        Ok(Self {
            peers: Mutex::new(Peers::new(sealer.server())),
            secret,
            sealer,
            socket,
            is_ipv6: address.is_ipv6(),
            changed: Arc::default(),
        })
    }

    /// The number of this server.
    pub const fn server(&self) -> u64 {
        self.sealer.server()
    }

    pub fn peers(&self) -> MutexGuard<'_, Peers> {
        self.peers.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Sends a voice to where somebody listens. It is dropped if the network is too slow.
    pub fn send_voice(&self, channels: Vec<u64>, speaker: Uuid, sequence: i64, audio: &[u8]) {
        let addresses = self.peers().listening(&channels, Instant::now());
        if addresses.is_empty() {
            return;
        }
        let packet = SharedPacket::Voice {
            channels,
            speaker,
            sequence,
            audio: audio.to_vec(),
        };
        if let Some(datagram) = self.sealer.seal(&packet) {
            for address in addresses {
                if let Err(error) = self.socket.try_send_to(&datagram, address) {
                    debug!("Failed to send a voice to {address}: {error}");
                }
            }
        }
    }

    async fn send(&self, packets: Vec<SharedPacket>, addresses: &[SocketAddr]) {
        for packet in packets {
            let Some(datagram) = self.sealer.seal(&packet) else {
                continue;
            };
            for address in addresses {
                if let Err(error) = self.socket.send_to(&datagram, address).await {
                    debug!("Failed to reach the server at {address}: {error}");
                }
            }
        }
    }

    /// Says what this server wants to hear.
    async fn send_hello(&self, wanted: &[u64]) {
        let (heard, addresses) = {
            let peers = self.peers();
            (peers.heard(), peers.addresses())
        };
        self.send(SharedPacket::hellos(wanted, &heard), &addresses)
            .await;
    }

    async fn send_members(&self, members: Vec<SharedMember>) {
        if !members.is_empty() {
            let addresses = self.peers().connected(Instant::now());
            self.send(SharedPacket::members(members), &addresses).await;
        }
    }

    /// Finds the configured servers until the server stops.
    async fn look_up(&self, servers: &[String]) {
        let mut addresses = vec![None; servers.len()];
        let mut interval = time::interval(LOOKUP_INTERVAL);
        loop {
            interval.tick().await;
            for (server, address) in servers.iter().zip(&mut addresses) {
                match lookup_host(server).await {
                    Ok(mut found) => {
                        *address = found.find_map(|found| self.reachable(found)).or(*address);
                    }
                    Err(error) if address.is_none() => {
                        warn!("Failed to find {server} for shared voice channels: {error}");
                    }
                    Err(error) => debug!("Failed to find {server} again: {error}"),
                }
            }
            let found = addresses.iter().flatten().copied();
            self.peers().set_configured(found.collect());
            self.changed.notify_one();
        }
    }

    /// The form in which the socket takes an address and also reports it.
    fn reachable(&self, address: SocketAddr) -> Option<SocketAddr> {
        match address.ip() {
            IpAddr::V4(ip) if self.is_ipv6 => {
                Some(SocketAddr::new(ip.to_ipv6_mapped().into(), address.port()))
            }
            IpAddr::V6(_) if !self.is_ipv6 => None,
            _ => Some(address),
        }
    }
}

/// Talks to the other servers until this one stops.
pub(super) struct SharedLoop {
    pub voice_chat: Arc<VoiceChat>,
    pub server: Arc<Server>,
    /// Where clients get voices from.
    pub clients: Arc<UdpSocket>,
}

/// What the next packets have to say.
#[derive(Default)]
struct Message {
    /// Whether a server has to know what this one hears, even if that is the same as before.
    hello: bool,
    /// Whether to send every member and not only those who changed.
    everyone: bool,
}

impl SharedLoop {
    pub async fn run(self) {
        let Some(shared) = &self.voice_chat.shared else {
            return;
        };
        let config = &self.server.advanced_config.networking.voice_chat.shared;
        tokio::select! {
            () = shared.look_up(&config.servers) => {}
            () = self.talk(shared) => {}
            () = self.server.stop_token.cancelled() => {}
        }
    }

    async fn talk(&self, shared: &SharedChannels) {
        let mut buffer = vec![0; MAX_DATAGRAM_SIZE];
        let mut repeat = time::interval(REPEAT);
        repeat.set_missed_tick_behavior(MissedTickBehavior::Skip);
        let (mut message, mut send_at, mut wanted) = (Message::default(), None, Vec::new());
        let mut warned = HashSet::new();
        loop {
            let collected = async {
                match send_at {
                    Some(at) => time::sleep_until(at).await,
                    None => future::pending().await,
                }
            };
            tokio::select! {
                received = shared.socket.recv_from(&mut buffer) => match received {
                    Ok((length, from)) => {
                        let now = Instant::now();
                        let arrival = shared.peers().receive(&shared.secret, &buffer[..length], from, now);
                        match arrival {
                            Arrival::Nothing => {}
                            Arrival::Answer { is_connected } => {
                                if is_connected {
                                    info!("Voice channels are shared with the server at {from}");
                                }
                                message.hello = true;
                                message.everyone |= is_connected;
                                send_at.get_or_insert_with(|| time::Instant::now() + COLLECT_TIME);
                            }
                            Arrival::Packet { server, packet } => self.take(server, packet).await,
                            Arrival::Unreadable => {
                                if warned.len() < MAX_WARNINGS && warned.insert(from.ip()) {
                                    warn!("{from} has another secret for shared voice channels");
                                }
                            }
                        }
                    }
                    // Windows reports that an earlier send reached a closed port.
                    Err(error) if error.kind() == ErrorKind::ConnectionReset => {}
                    Err(error) => {
                        debug!("Failed to receive from other servers: {error}");
                        time::sleep(COLLECT_TIME).await;
                    }
                },
                () = shared.changed.notified() => {
                    send_at.get_or_insert_with(|| time::Instant::now() + COLLECT_TIME);
                }
                () = collected => {
                    send_at = None;
                    self.send(shared, std::mem::take(&mut message), &mut wanted).await;
                }
                _ = repeat.tick() => {
                    self.expire(shared);
                    let everything = Message { hello: true, everyone: true };
                    self.send(shared, everything, &mut wanted).await;
                }
            }
        }
    }

    async fn send(&self, shared: &SharedChannels, message: Message, wanted: &mut Vec<u64>) {
        let (now_wanted, members) = {
            let mut registry = self.voice_chat.registry();
            let mut members = registry.take_network_changes();
            if message.everyone {
                members.extend(registry.shared_members());
            }
            (registry.wanted_channels(), members)
        };
        if message.hello || now_wanted != *wanted {
            *wanted = now_wanted;
            shared.send_hello(wanted).await;
        }
        shared.send_members(members).await;
    }

    /// Forgets servers and members without news.
    fn expire(&self, shared: &SharedChannels) {
        let now = Instant::now();
        for address in shared.peers().expire(now) {
            info!("The server at {address} no longer shares voice channels");
        }
        let mut registry = self.voice_chat.registry();
        for (id, channels) in registry.expire_remote(now) {
            send_state(&registry, id, registry.players_in(&channels));
        }
    }

    async fn take(&self, server: u64, packet: SharedPacket) {
        match packet {
            SharedPacket::Hello { .. } => {}
            SharedPacket::Members(members) => {
                let now = Instant::now();
                let mut registry = self.voice_chat.registry();
                for member in members {
                    let id = member.id;
                    let channels = registry.update_remote(server, member, now);
                    send_state(&registry, id, registry.players_in(&channels));
                }
            }
            SharedPacket::Voice {
                channels,
                speaker,
                sequence,
                audio,
            } => {
                self.play(server, &channels, speaker, sequence, &audio)
                    .await;
            }
        }
    }

    /// Lets the listeners here hear somebody on another server.
    async fn play(
        &self,
        server: u64,
        channels: &[u64],
        speaker: Uuid,
        sequence: i64,
        audio: &[u8],
    ) {
        let (sequence, listeners) = {
            let mut registry = self.voice_chat.registry();
            // Another server cannot speak for a player who is here.
            if registry.has_player(speaker) {
                return;
            }
            let now = Instant::now();
            let Some(sequence) = registry.sequence(speaker, Some(server), sequence, now) else {
                return;
            };
            (sequence, registry.listeners(channels))
        };
        for (address, secret) in listeners {
            let sound = ClientboundVoice::GroupSound {
                sender: speaker,
                audio,
                sequence,
            };
            send_sound(&self.clients, &secret, &sound, address).await;
        }
    }
}
