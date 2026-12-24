//! Shows plugins the packets of Java clients they listen to.
//!
//! Plugins see packets on threads of their own, as on Paper's network threads: they may block and
//! need a larger stack than the server's worker threads have. Clients that another plugin
//! translates for are left out: their packets may have either version's format here.

use std::{
    net::SocketAddr,
    sync::{
        Arc, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc::{Sender, channel},
    },
};

use arc_swap::ArcSwap;
use bytes::Bytes;
use puffkin_core::{
    entity::player::Player,
    net::ClientPlatform,
    plugin::{
        BoxFuture, EventRwHandler,
        server::packet::{
            JavaPendingPacketReceivedEvent, JavaPendingPacketSentEvent, PacketReceivedEvent,
            PacketSentEvent,
        },
    },
    server::Server,
};
use puffkin_data::packet::{CURRENT_MC_VERSION, clientbound, serverbound};
use puffkin_protocol::{ConnectionState, RawPacket, codec::var_int::VarInt, ser::NetworkWriteExt};
use soulshale_abi::{
    Status,
    network::{packet_direction, packet_state},
    status,
};
use soulshale_plugin_host::{
    Around, PacketInterest, PacketProtocol, PacketStage, Peer, Verdict, http::HttpPort,
};
use tokio::{runtime::Handle, sync::oneshot};
use uuid::Uuid;

use crate::{
    bridge::Bridge,
    events::listen,
    main_thread::{STACK_SIZE, run_job},
};

/// As many as Paper has by default.
const THREADS: u64 = 4;
/// Packets plugins may feed a player that the server has not handled yet.
const MAX_FED: usize = 1024;

type Job = Box<dyn FnOnce() + Send>;

/// The packets plugins listen to, of one state and direction.
#[derive(Clone, Default)]
struct Wanted {
    all: bool,
    ids: Vec<i32>,
}

impl Wanted {
    const fn any(&self) -> bool {
        self.all || !self.ids.is_empty()
    }

    fn has(&self, id: i32) -> bool {
        self.all || self.ids.contains(&id)
    }
}

const STATES: usize = packet_state::PLAY as usize + 1;
const DIRECTIONS: usize = 2;

/// The server's side of the plugins' packet listeners.
pub struct Packets {
    wanted: ArcSwap<[[Wanted; DIRECTIONS]; STATES]>,
    threads: Vec<Sender<Job>>,
    /// For what players send: the tick waits for it, so it must not queue behind other packets.
    play_received: Sender<Job>,
    /// Which of [`HANDLERS`] are registered.
    registered: [AtomicBool; HANDLERS.len()],
    /// Payloads a plugin fed past the listeners, with their player.
    silent: std::sync::Mutex<Vec<(Uuid, Bytes)>>,
}

/// The states and the direction whose packets an event has, with what registers its handler.
type Handler = (&'static [u32], u32, fn(&Arc<Bridge>));

const PENDING: &[u32] = &[
    packet_state::HANDSHAKE,
    packet_state::STATUS,
    packet_state::LOGIN,
    packet_state::CONFIGURATION,
];
const PLAY: &[u32] = &[packet_state::PLAY];

const HANDLERS: [Handler; 4] = [
    (PENDING, packet_direction::CLIENTBOUND, |bridge| {
        listen::<JavaPendingPacketSentEvent>(bridge);
    }),
    (PENDING, packet_direction::SERVERBOUND, |bridge| {
        listen::<JavaPendingPacketReceivedEvent>(bridge);
    }),
    (PLAY, packet_direction::CLIENTBOUND, |bridge| {
        listen::<PacketSentEvent>(bridge);
    }),
    (PLAY, packet_direction::SERVERBOUND, |bridge| {
        listen::<PacketReceivedEvent>(bridge);
    }),
];

/// Registers the handlers of the packets plugins listen to by now.
pub fn register(bridge: &Arc<Bridge>) {
    let wanted = bridge.game.packets.wanted.load();
    for ((states, direction, listen), registered) in
        HANDLERS.iter().zip(&bridge.game.packets.registered)
    {
        if states
            .iter()
            .any(|state| wanted[*state as usize][*direction as usize].any())
            && !registered.swap(true, Ordering::Relaxed)
        {
            listen(bridge);
        }
    }
}

impl Packets {
    pub fn new(runtime: &Handle) -> std::io::Result<Self> {
        let threads = (0..THREADS)
            .map(|i| spawn(&i.to_string(), runtime.clone()))
            .collect::<std::io::Result<_>>()?;
        Ok(Self {
            wanted: ArcSwap::default(),
            threads,
            play_received: spawn("Play", runtime.clone())?,
            registered: Default::default(),
            silent: std::sync::Mutex::default(),
        })
    }

    fn wants(&self, state: u32, direction: u32, id: i32) -> bool {
        self.wanted.load()[state as usize][direction as usize].has(id)
    }

    /// The thread for a connection's packets of a state and direction, so they stay in order.
    fn thread(&self, connection: u64, state: u32, direction: u32) -> &Sender<Job> {
        if (state, direction) == (packet_state::PLAY, packet_direction::SERVERBOUND) {
            &self.play_received
        } else {
            &self.threads[(connection % THREADS) as usize]
        }
    }

    async fn run<R: Send + 'static>(
        thread: &Sender<Job>,
        job: impl FnOnce() -> R + Send + 'static,
    ) -> Option<R> {
        let (done, result) = oneshot::channel();
        thread
            .send(Box::new(move || {
                let _ = done.send(job());
            }))
            .ok()?;
        result.await.ok()
    }

    /// Handles a packet as if the client sent it. `false` when too many wait.
    pub fn feed(&self, player: &Player, id: i32, payload: Bytes, silent: bool) -> bool {
        if player.inbound_packets.len() >= MAX_FED {
            return false;
        }
        if silent {
            self.silent
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push((player.gameprofile.id, payload.clone()));
        }
        player.inbound_packets.push(RawPacket { id, payload });
        true
    }

    /// Whether this very payload was fed past the listeners, which is forgotten with that.
    fn take_silent(&self, player: &Player, payload: &Bytes) -> bool {
        let mut silent = self.silent.lock().unwrap_or_else(PoisonError::into_inner);
        let found = silent.iter().position(|(id, fed)| {
            *id == player.gameprofile.id
                && fed.as_ptr() == payload.as_ptr()
                && fed.len() == payload.len()
        });
        found.map(|i| silent.swap_remove(i)).is_some()
    }

    /// Forgets the packets of a player who left.
    pub fn forget(&self, player: Uuid) {
        self.silent
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|(id, _)| *id != player);
    }
}

fn spawn(name: &str, runtime: Handle) -> std::io::Result<Sender<Job>> {
    let (sender, jobs) = channel::<Job>();
    std::thread::Builder::new()
        .name(format!("Bukkit-Net-{name}"))
        .stack_size(STACK_SIZE)
        .spawn(move || {
            let _runtime = runtime.enter();
            for job in jobs {
                run_job(job);
            }
        })?;
    Ok(sender)
}

impl PacketProtocol for Packets {
    fn version(&self) -> i32 {
        CURRENT_MC_VERSION.protocol_version()
    }

    fn names(&self, state: u32, direction: u32) -> &'static [&'static str] {
        match (state, direction) {
            (packet_state::HANDSHAKE, packet_direction::SERVERBOUND) => {
                serverbound::handshake::NAMES
            }
            (packet_state::STATUS, packet_direction::SERVERBOUND) => serverbound::status::NAMES,
            (packet_state::LOGIN, packet_direction::SERVERBOUND) => serverbound::login::NAMES,
            (packet_state::CONFIGURATION, packet_direction::SERVERBOUND) => {
                serverbound::config::NAMES
            }
            (packet_state::PLAY, packet_direction::SERVERBOUND) => serverbound::play::NAMES,
            (packet_state::STATUS, packet_direction::CLIENTBOUND) => clientbound::status::NAMES,
            (packet_state::LOGIN, packet_direction::CLIENTBOUND) => clientbound::login::NAMES,
            (packet_state::CONFIGURATION, packet_direction::CLIENTBOUND) => {
                clientbound::config::NAMES
            }
            (packet_state::PLAY, packet_direction::CLIENTBOUND) => clientbound::play::NAMES,
            _ => &[],
        }
    }

    /// The next tick registers the handlers this needs.
    fn interest(&self, interests: &[PacketInterest]) {
        let mut wanted: [[Wanted; DIRECTIONS]; STATES] = Default::default();
        for interest in interests {
            let direction = match interest.stage {
                PacketStage::Serverbound => packet_direction::SERVERBOUND,
                PacketStage::Broadcast | PacketStage::Receiver => packet_direction::CLIENTBOUND,
            };
            let wanted = &mut wanted[interest.state as usize][direction as usize];
            match interest.id {
                Some(id) => wanted.ids.push(id),
                None => wanted.all = true,
            }
        }
        self.wanted.store(Arc::new(wanted));
    }
}

/// The game port has no HTTP. A refusal would have the layer ask again every second, so it only
/// never gets a request.
pub struct NoHttp;

impl HttpPort for NoHttp {
    fn set_wanted(&self, _: bool) {}

    fn write(&self, _: u32, _: u64, _: &[u8]) -> Status {
        status::NOT_FOUND
    }

    fn close(&self, _: u32, _: u64) -> Status {
        status::NOT_FOUND
    }

    fn drop_plugin(&self, _: u32) {}
}

/// A packet's id and payload.
pub fn split(body: &Bytes) -> Option<(i32, Bytes)> {
    let mut rest = &body[..];
    let id = VarInt::decode(&mut rest).ok()?.0;
    Some((id, body.slice(body.len() - rest.len()..)))
}

fn join(id: i32, payload: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(VarInt::MAX_SIZE.get() + payload.len());
    // Writing to a vector can't fail
    let _ = body.write_var_int(&VarInt(id));
    body.extend_from_slice(payload);
    body
}

const fn state(state: ConnectionState) -> u32 {
    match state {
        ConnectionState::HandShake => packet_state::HANDSHAKE,
        ConnectionState::Status => packet_state::STATUS,
        ConnectionState::Login | ConnectionState::Transfer => packet_state::LOGIN,
        ConnectionState::Config => packet_state::CONFIGURATION,
        ConnectionState::Play => packet_state::PLAY,
    }
}

fn peer(connection: u64, address: SocketAddr, player: Option<Uuid>) -> Peer {
    Peer {
        // The server counts from 0, which stands for no connection here
        connection: connection + 1,
        player: player.map_or(0, |id| id.as_u128()),
        address: Some(address),
    }
}

impl Bridge {
    /// What the listeners make of a packet, and what they send around it.
    async fn show(
        &self,
        direction: u32,
        state: u32,
        peer: Peer,
        id: i32,
        payload: &Bytes,
    ) -> (Verdict, Around) {
        let pass = (Verdict::Pass, Around::default());
        let Some(bridge) = self.this() else {
            return pass;
        };
        let payload = payload.clone();
        let thread = self.game.packets.thread(peer.connection, state, direction);
        Packets::run(thread, move || {
            let body = join(id, &payload);
            let mut around = Around::default();
            let verdict = if direction == packet_direction::SERVERBOUND {
                bridge.host.packet_serverbound(peer, state, id, &body)
            } else {
                bridge
                    .host
                    .packet_clientbound(peer, state, id, &body, &mut around)
            };
            (verdict, around)
        })
        .await
        .unwrap_or(pass)
    }
}

/// Writes a verdict into the event of a packet.
macro_rules! apply {
    ($event:ident, $verdict:expr) => {
        match $verdict {
            Verdict::Pass => {}
            Verdict::Drop => $event.cancelled = true,
            Verdict::Replace(body) => match split(&body.into()) {
                Some((id, payload)) => {
                    $event.packet_id = id;
                    $event.payload = payload;
                }
                None => $event.cancelled = true,
            },
        }
    };
}

macro_rules! pending {
    ($event:ty, $direction:expr) => {
        impl EventRwHandler<$event> for Bridge {
            fn handle<'a>(
                &'a self,
                _: &'a Arc<Server>,
                event: &'a mut $event,
            ) -> BoxFuture<'a, ()> {
                Box::pin(async move {
                    let state = state(event.state);
                    // The status is the same for every version
                    let translated = event.version != CURRENT_MC_VERSION
                        && matches!(state, packet_state::LOGIN | packet_state::CONFIGURATION);
                    if event.cancelled
                        || translated
                        || !self.game.packets.wants(state, $direction, event.packet_id)
                    {
                        return;
                    }
                    let peer = peer(event.connection_id, event.address, event.player);
                    let (verdict, _) = self
                        .show($direction, state, peer, event.packet_id, &event.payload)
                        .await;
                    apply!(event, verdict);
                })
            }
        }
    };
}

pending!(JavaPendingPacketSentEvent, packet_direction::CLIENTBOUND);
pending!(
    JavaPendingPacketReceivedEvent,
    packet_direction::SERVERBOUND
);

impl EventRwHandler<PacketReceivedEvent> for Bridge {
    fn handle<'a>(
        &'a self,
        _: &'a Arc<Server>,
        event: &'a mut PacketReceivedEvent,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let player = event.player.clone();
            let ClientPlatform::Java(client) = &*player.client else {
                return;
            };
            if self.game.packets.take_silent(&player, &event.payload)
                || event.cancelled
                || client.version.load() != CURRENT_MC_VERSION
                || !self.game.packets.wants(
                    packet_state::PLAY,
                    packet_direction::SERVERBOUND,
                    event.packet_id,
                )
            {
                return;
            }
            let peer = peer(client.id, client.address, Some(player.gameprofile.id));
            let (verdict, _) = self
                .show(
                    packet_direction::SERVERBOUND,
                    packet_state::PLAY,
                    peer,
                    event.packet_id,
                    &event.payload,
                )
                .await;
            apply!(event, verdict);
        })
    }
}

impl EventRwHandler<PacketSentEvent> for Bridge {
    fn handle<'a>(
        &'a self,
        _: &'a Arc<Server>,
        event: &'a mut PacketSentEvent,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let player = event.player.clone();
            let ClientPlatform::Java(client) = &*player.client else {
                return;
            };
            if event.cancelled
                || client.version.load() != CURRENT_MC_VERSION
                || !self.game.packets.wants(
                    packet_state::PLAY,
                    packet_direction::CLIENTBOUND,
                    event.packet_id,
                )
            {
                return;
            }
            let peer = peer(client.id, client.address, Some(player.gameprofile.id));
            let (verdict, around) = self
                .show(
                    packet_direction::CLIENTBOUND,
                    packet_state::PLAY,
                    peer,
                    event.packet_id,
                    &event.payload,
                )
                .await;
            // The event can't change a packet, so another one takes its place among those sent
            // with it
            let mut packets = around.before;
            match verdict {
                Verdict::Pass if packets.is_empty() => {}
                Verdict::Pass => {
                    packets.push(join(event.packet_id, &event.payload));
                    event.cancelled = true;
                }
                Verdict::Drop => event.cancelled = true,
                Verdict::Replace(body) => {
                    packets.push(body);
                    event.cancelled = true;
                }
            }
            packets.extend(around.after);
            event
                .extra_packets
                .extend(packets.into_iter().filter_map(|body| split(&body.into())));
        })
    }
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "a test may panic")]
mod tests {
    use super::*;

    #[test]
    fn a_body_splits_into_its_id_and_payload() {
        // 300 takes two bytes: 0xAC 0x02
        let body = Bytes::from_static(&[0xac, 0x02, 7, 8]);
        let (id, payload) = split(&body).unwrap();
        assert_eq!((id, &payload[..]), (300, &[7, 8][..]));
        assert_eq!(join(id, &payload), body);
        assert!(split(&Bytes::from_static(&[0xac])).is_none());
    }

    #[test]
    fn plugins_get_only_the_packets_they_want() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let packets = Packets::new(runtime.handle()).unwrap();
        let interest = |stage, id| PacketInterest {
            stage,
            state: packet_state::PLAY,
            id,
        };
        packets.interest(&[
            interest(PacketStage::Receiver, Some(3)),
            interest(PacketStage::Serverbound, None),
        ]);
        let wants = |direction, id| packets.wants(packet_state::PLAY, direction, id);
        assert!(wants(packet_direction::CLIENTBOUND, 3));
        assert!(!wants(packet_direction::CLIENTBOUND, 4));
        assert!(wants(packet_direction::SERVERBOUND, 4));
        assert!(!packets.wants(packet_state::LOGIN, packet_direction::SERVERBOUND, 4));
    }
}
