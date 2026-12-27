//! One player: logs in, walks, answers the server and counts what it gets.

use std::collections::{HashMap, HashSet};
use std::f64::consts::TAU;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::{MissedTickBehavior, interval, timeout};

use crate::wire::{Ids, Packet, Reader, Writer, connect, put_string, put_varint, varint};

const TICK: Duration = Duration::from_millis(50);
const LOGIN_TIMEOUT: Duration = Duration::from_mins(2);
/// Blocks per tick of a walking player.
const WALK: f64 = 0.2158;
/// Chunks a tick the client asks for. The game settles at up to 64.
const CHUNKS_PER_TICK: f32 = 64.0;
/// The chunks around a player that have to be there before the player counts as in the world.
const NEAR: i32 = 2;

/// Packets from the player in the play state. The two versions agree on them.
mod to_server {
    pub const ACCEPT_TELEPORT: i32 = 0;
    pub const CHUNK_BATCH_RECEIVED: i32 = 11;
    pub const TICK_END: i32 = 13;
    pub const KEEP_ALIVE: i32 = 28;
    pub const MOVE: i32 = 31;
    pub const LOADED: i32 = 44;
    pub const PONG: i32 = 45;
}

/// Packets of the configuration state, the same in both versions and mostly both ways.
mod config {
    pub const DISCONNECT: i32 = 2;
    pub const FINISH: i32 = 3;
    pub const KEEP_ALIVE: i32 = 4;
    pub const PING: i32 = 5;
    pub const KNOWN_PACKS: i32 = 15;
    pub const CODE_OF_CONDUCT: i32 = 20;
    pub const ANSWER_KNOWN_PACKS: i32 = 7;
    pub const ACCEPT_CODE_OF_CONDUCT: i32 = 9;
}

#[derive(Default)]
pub struct Seen {
    pub spawned: Option<Instant>,
    pub near: Option<Instant>,
    /// When the last chunk of the view arrived.
    pub complete: Option<Instant>,
    pub lost: Option<String>,
    pub position: [f64; 3],
    pub loaded: HashSet<(i32, i32)>,
    /// Chunks since the last reset, also those that are gone again.
    pub received: HashSet<(i32, i32)>,
    pub teleports: u64,
    pub moves: u64,
    pub packets: u64,
    /// Every game time the server sent and when it arrived.
    pub times: Vec<(Instant, i64)>,
    pub explosions: Vec<Instant>,
    /// The kind of every entity the player sees now.
    pub entities: HashMap<i32, i32>,
    /// How many of each kind came into sight since the last reset.
    pub appeared: HashMap<i32, u64>,
}

impl Seen {
    pub fn reset(&mut self) {
        self.near = None;
        self.complete = None;
        self.received.clear();
        self.teleports = 0;
        self.moves = 0;
        self.packets = 0;
        self.times.clear();
        self.explosions.clear();
        self.appeared.clear();
    }

    fn chunk(&self) -> (i32, i32) {
        let chunk = |at: f64| (at.floor() as i32) >> 4;
        (chunk(self.position[0]), chunk(self.position[2]))
    }

    pub fn missing(&self, view: i32) -> usize {
        let (x, z) = self.chunk();
        footprint(view)
            .filter(|(dx, dz)| !self.loaded.contains(&(x + dx, z + dz)))
            .count()
    }

    fn update_view(&mut self, view: i32) {
        if self.spawned.is_none() || self.complete.is_some() {
            return;
        }
        let (x, z) = self.chunk();
        let near = |dx| (-NEAR..=NEAR).map(move |dz| (x + dx, z + dz));
        if self.near.is_none()
            && (-NEAR..=NEAR)
                .flat_map(near)
                .all(|at| self.loaded.contains(&at))
        {
            self.near = Some(Instant::now());
        }
        if self.near.is_some() && self.missing(view) == 0 {
            self.complete = Some(Instant::now());
        }
    }
}

/// The chunks a server sends for a view distance, like `ChunkTrackingView.isWithinDistance`.
pub fn footprint(view: i32) -> impl Iterator<Item = (i32, i32)> {
    let outside = |d: i32| (d.abs() - 2).max(0).pow(2);
    let range = -view - 1..=view + 1;
    range
        .clone()
        .flat_map(move |x| range.clone().map(move |z| (x, z)))
        .filter(move |(x, z)| outside(*x) + outside(*z) < view * view)
}

pub struct Bot {
    seen: Arc<Mutex<Seen>>,
    /// Blocks around the start in which the player walks. Stands at zero.
    pub roam: Arc<AtomicU32>,
    tasks: [JoinHandle<()>; 2],
}

impl Bot {
    pub fn seen(&self) -> MutexGuard<'_, Seen> {
        lock(&self.seen)
    }

    pub async fn join(ids: Ids, port: u16, index: usize, view: i32) -> Result<Self, String> {
        let login = timeout(LOGIN_TIMEOUT, login(ids, port, index, view));
        let (reader, writer) = login
            .await
            .map_err(|_| "The login took too long".to_owned())??;
        let seen = Arc::new(Mutex::new(Seen::default()));
        let roam = Arc::new(AtomicU32::new(0));
        let (send, replies) = mpsc::unbounded_channel();
        let read = tokio::spawn(read(ids, reader, view, seen.clone(), send));
        let write = tokio::spawn(write(writer, seen.clone(), roam.clone(), replies, index));
        Ok(Self {
            seen,
            roam,
            tasks: [read, write],
        })
    }
}

impl Drop for Bot {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

fn lock(seen: &Mutex<Seen>) -> MutexGuard<'_, Seen> {
    seen.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn name(index: usize) -> String {
    format!("bot{index:05}")
}

async fn login(ids: Ids, port: u16, index: usize, view: i32) -> Result<(Reader, Writer), String> {
    let text = |error: std::io::Error| error.to_string();
    let (mut reader, mut writer) = connect(port).await.map_err(text)?;
    let mut hello = Vec::new();
    put_varint(&mut hello, ids.protocol);
    put_string(&mut hello, "127.0.0.1");
    hello.extend_from_slice(&port.to_be_bytes());
    hello.push(2);
    writer.queue(0, &hello);
    let mut start = Vec::new();
    put_string(&mut start, &name(index));
    start.extend_from_slice(&(index as u128 + 1).to_be_bytes());
    writer.queue(0, &start);
    writer.flush().await.map_err(text)?;

    // Since 26.4, compression only starts after the player has confirmed the login.
    let mut compress_later = false;
    loop {
        let packet = reader.next(|_| true).await.map_err(text)?;
        match packet.id {
            0 => return Err(readable(packet.body)),
            1 => return Err("The server wants an account".to_owned()),
            2 => break,
            3 if ids.protocol == 777 => {
                reader.compressed = true;
                writer.compressed = true;
            }
            3 => compress_later = true,
            _ => {}
        }
    }
    writer.queue(3, &[]);
    writer.flush().await.map_err(text)?;
    if compress_later {
        reader.compressed = true;
        writer.compressed = true;
    }

    let mut settings = Vec::new();
    put_string(&mut settings, "en_us");
    // View distance, chat, colours, skin, right hand, no filter, listed, all particles.
    settings.extend_from_slice(&[view as u8, 0, 1, 0x7f, 1, 0, 1, 0]);
    writer.queue(0, &settings);
    writer.flush().await.map_err(text)?;
    loop {
        let packet = reader.next(|_| true).await.map_err(text)?;
        match packet.id {
            config::DISCONNECT => return Err(readable(packet.body)),
            config::KEEP_ALIVE => writer.queue(config::KEEP_ALIVE, packet.body),
            config::PING => writer.queue(config::PING, packet.body),
            config::KNOWN_PACKS => writer.queue(config::ANSWER_KNOWN_PACKS, &[0]),
            config::CODE_OF_CONDUCT => writer.queue(config::ACCEPT_CODE_OF_CONDUCT, &[]),
            config::FINISH => {
                writer.queue(config::FINISH, &[]);
                writer.flush().await.map_err(text)?;
                return Ok((reader, writer));
            }
            _ => continue,
        }
        writer.flush().await.map_err(text)?;
    }
}

/// The reason in a packet that ends the connection, without the bytes around its text.
fn readable(body: &[u8]) -> String {
    let text = String::from_utf8_lossy(body);
    text.chars()
        .filter(|c| c.is_ascii_graphic() || *c == ' ')
        .collect()
}

enum Reply {
    Packet(i32, Vec<u8>),
    Teleport { id: i32, look: [u8; 8] },
}

async fn read(
    ids: Ids,
    mut reader: Reader,
    view: i32,
    seen: Arc<Mutex<Seen>>,
    replies: mpsc::UnboundedSender<Reply>,
) {
    let error = loop {
        let packet = match reader.next(|id| ids.whole(id)).await {
            Ok(packet) => packet,
            Err(error) => break error.to_string(),
        };
        if packet.id == ids.disconnect {
            break readable(packet.body);
        }
        let send = |reply| replies.send(reply).is_ok();
        if handle(&ids, &packet, view, &mut lock(&seen), send).is_none() {
            break format!("Could not read packet {}", packet.id);
        }
        if replies.is_closed() {
            return;
        }
    };
    lock(&seen).lost.get_or_insert(error);
}

/// Nothing if the packet is broken.
fn handle(
    ids: &Ids,
    packet: &Packet,
    view: i32,
    seen: &mut Seen,
    send: impl FnOnce(Reply) -> bool,
) -> Option<()> {
    let mut body = packet.body;
    let id = packet.id;
    seen.packets += 1;
    if id == ids.chunk {
        let at = (
            i32::from_be_bytes(take(&mut body)?),
            i32::from_be_bytes(take(&mut body)?),
        );
        seen.loaded.insert(at);
        seen.received.insert(at);
        seen.update_view(view);
    } else if id == ids.forget_chunk {
        // One number of 64 bits with z in the upper half.
        let z = i32::from_be_bytes(take(&mut body)?);
        let x = i32::from_be_bytes(take(&mut body)?);
        seen.loaded.remove(&(x, z));
    } else if id == ids.chunk_batch_finished {
        let rate = CHUNKS_PER_TICK.to_be_bytes().to_vec();
        send(Reply::Packet(to_server::CHUNK_BATCH_RECEIVED, rate));
    } else if id == ids.keep_alive {
        send(Reply::Packet(to_server::KEEP_ALIVE, body.to_vec()));
    } else if id == ids.ping {
        send(Reply::Packet(to_server::PONG, body.to_vec()));
    } else if id == ids.position {
        send(teleport(body, view, seen)?);
    } else if id == ids.time {
        let time = i64::from_be_bytes(take(&mut body)?);
        seen.times.push((Instant::now(), time));
    } else if id == ids.explode {
        seen.explosions.push(Instant::now());
    } else if id == ids.add_entity {
        let entity = take_varint(&mut body)?;
        take::<16>(&mut body)?;
        let kind = take_varint(&mut body)?;
        seen.entities.insert(entity, kind);
        *seen.appeared.entry(kind).or_default() += 1;
    } else if id == ids.remove_entities {
        for _ in 0..take_varint(&mut body)? {
            seen.entities.remove(&take_varint(&mut body)?);
        }
    } else if id == ids.health && f32::from_be_bytes(take(&mut body)?) <= 0.0 {
        seen.lost.get_or_insert("The player died".to_owned());
    }
    Some(())
}

fn teleport(mut body: &[u8], view: i32, seen: &mut Seen) -> Option<Reply> {
    let id = take_varint(&mut body)?;
    let mut to = [0.0; 3];
    for axis in &mut to {
        *axis = f64::from_be_bytes(take(&mut body)?);
    }
    take::<24>(&mut body)?;
    let look = take(&mut body)?;
    let relative = i32::from_be_bytes(take(&mut body)?);
    for (axis, value) in to.iter().enumerate() {
        if relative & (1 << axis) == 0 {
            seen.position[axis] = 0.0;
        }
        seen.position[axis] += value;
    }
    seen.teleports += 1;
    seen.spawned.get_or_insert_with(Instant::now);
    seen.update_view(view);
    Some(Reply::Teleport { id, look })
}

fn take<const N: usize>(body: &mut &[u8]) -> Option<[u8; N]> {
    let (head, rest) = body.split_first_chunk()?;
    *body = rest;
    Some(*head)
}

fn take_varint(body: &mut &[u8]) -> Option<i32> {
    let (value, length) = varint(body)?;
    *body = &body[length..];
    Some(value)
}

async fn write(
    mut writer: Writer,
    seen: Arc<Mutex<Seen>>,
    roam: Arc<AtomicU32>,
    mut replies: mpsc::UnboundedReceiver<Reply>,
    index: usize,
) {
    let mut clock = interval(TICK);
    clock.set_missed_tick_behavior(MissedTickBehavior::Burst);
    let mut walk = None;
    let mut look = [0; 8];
    let mut confirmed = false;
    loop {
        tokio::select! {
            reply = replies.recv() => match reply {
                None => return,
                Some(Reply::Packet(id, body)) => writer.queue(id, &body),
                Some(Reply::Teleport { id, look: to }) => {
                    look = to;
                    let position = lock(&seen).position;
                    walk = Some(Walk::new(position, index));
                    let mut body = Vec::new();
                    put_varint(&mut body, id);
                    put_place(&mut body, position, look);
                    writer.queue(to_server::ACCEPT_TELEPORT, &body);
                    if !confirmed {
                        writer.queue(to_server::LOADED, &[]);
                        confirmed = true;
                    }
                }
            },
            _ = clock.tick() => {
                let Some(walk) = &mut walk else { continue };
                let roam = roam.load(Relaxed);
                if roam > 0 {
                    let position = walk.step(f64::from(roam));
                    let mut seen = lock(&seen);
                    seen.position = position;
                    seen.moves += 1;
                    drop(seen);
                    let mut body = Vec::new();
                    put_place(&mut body, position, look);
                    body.push(1); // On the ground.
                    writer.queue(to_server::MOVE, &body);
                }
                writer.queue(to_server::TICK_END, &[]);
            }
        }
        if let Err(error) = writer.flush().await {
            lock(&seen).lost.get_or_insert(error.to_string());
            return;
        }
    }
}

fn put_place(body: &mut Vec<u8>, position: [f64; 3], look: [u8; 8]) {
    for axis in position {
        body.extend_from_slice(&axis.to_be_bytes());
    }
    body.extend_from_slice(&look);
}

/// Walks straight and turns every two seconds or at the edge. The same in every run.
struct Walk {
    start: [f64; 3],
    position: [f64; 3],
    angle: f64,
    steps: u64,
    random: u64,
}

impl Walk {
    const fn new(start: [f64; 3], index: usize) -> Self {
        Self {
            start,
            position: start,
            angle: index as f64,
            steps: 0,
            random: index as u64 + 1,
        }
    }

    fn turn(&mut self) {
        // SplitMix64
        self.random = self.random.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut bits = self.random;
        bits = (bits ^ (bits >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        bits = (bits ^ (bits >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        self.angle = ((bits ^ (bits >> 31)) >> 11) as f64 / (1u64 << 53) as f64 * TAU;
    }

    fn step(&mut self, roam: f64) -> [f64; 3] {
        const TICKS_STRAIGHT: u64 = 40;
        self.steps += 1;
        if self.steps.is_multiple_of(TICKS_STRAIGHT) {
            self.turn();
        }
        let (sin, cos) = self.angle.sin_cos();
        let (x, z) = (self.position[0] + cos * WALK, self.position[2] + sin * WALK);
        if (x - self.start[0]).abs() > roam || (z - self.start[2]).abs() > roam {
            self.turn();
        } else {
            self.position[0] = x;
            self.position[2] = z;
        }
        self.position
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_view_has_the_chunks_vanilla_sends() {
        // The number the hosting benchmarks saw from three servers.
        assert_eq!(footprint(8).count(), 329);
        assert!(footprint(10).any(|at| at == (11, 0)));
        assert!(!footprint(10).any(|at| at == (11, 11)));
    }

    #[test]
    fn walking_players_stay_in_their_area() {
        let mut walk = Walk::new([100.5, 200.0, -7.5], 3);
        let mut farthest = 0.0f64;
        for _ in 0..10_000 {
            let [x, y, z] = walk.step(20.0);
            assert_eq!(y, 200.0);
            farthest = farthest.max((x - 100.5).abs()).max((z + 7.5).abs());
        }
        assert!((15.0..=20.0).contains(&farthest));
    }

    #[test]
    fn a_relative_teleport_adds_to_the_position() {
        let mut seen = Seen {
            position: [10.0, 64.0, 5.0],
            ..Seen::default()
        };
        let mut body = vec![7];
        for value in [1.0f64, 100.0, 2.0, 0.0, 0.0, 0.0] {
            body.extend_from_slice(&value.to_be_bytes());
        }
        body.extend_from_slice(&[0; 8]);
        body.extend_from_slice(&1i32.to_be_bytes());
        assert!(teleport(&body, 2, &mut seen).is_some());
        assert_eq!(seen.position, [11.0, 100.0, 2.0]);
    }
}
