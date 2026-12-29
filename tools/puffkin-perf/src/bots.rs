//! Clients that move, acknowledge chunks and remember which ones they have.

use std::f64::consts::TAU;
use std::io::Write;
use std::net::SocketAddr;
use std::num::NonZero;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use puffkin_data::packet::CURRENT_MC_VERSION;
use puffkin_headless_client_bot::bot::{HeadlessBot, send_framed_packet};
use puffkin_protocol::java::client::play::{
    CChunkBatchEnd, CChunkData, CKeepAlive, CPlayerPosition, CUnloadChunk,
};
use puffkin_protocol::java::server::play::{
    SChunkBatch, SClientTickEnd, SConfirmTeleport, SKeepAlive, SPlayerPosition, SUseItemOn,
};
use puffkin_protocol::packet::MultiVersionJavaPacket;
use puffkin_protocol::ser::{NetworkWriteExt, WritingError};
use puffkin_protocol::{ClientPacket, RawPacket, ServerPacket, VarInt};
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector2::Vector2;
use puffkin_util::math::vector3::Vector3;
use puffkin_util::version::JavaMinecraftVersion;
use puffkin_world::cylindrical_chunk_iterator::Cylindrical;
use rustc_hash::FxHashSet;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::{Instant, MissedTickBehavior, interval};

const TICK: Duration = Duration::from_millis(50);
/// Chunks the client asks for per tick. The vanilla client settles at up to 64.
const CHUNKS_PER_TICK: f32 = 64.0;

#[derive(Clone, Copy)]
pub enum Movement {
    Stand,
    /// Walks a small circle around the start.
    Circle,
    /// Flies along +X, in blocks per tick.
    Fly(f64),
}

#[derive(Default)]
struct Shared {
    moving: AtomicBool,
    moves: AtomicU64,
    chunks: AtomicU64,
    teleports: AtomicU64,
    loaded: Mutex<FxHashSet<(i32, i32)>>,
    position: Mutex<Vector3<f64>>,
    failure: Mutex<Option<String>>,
}

impl Shared {
    fn fail(&self, reason: String) {
        self.failure
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_or_insert(reason);
    }

    fn position(&self) -> Vector3<f64> {
        *self.position.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub struct Bot {
    pub name: String,
    view_distance: NonZero<u8>,
    shared: Arc<Shared>,
    replies: mpsc::UnboundedSender<Reply>,
    tasks: [JoinHandle<()>; 2],
}

/// Counters at one moment, to measure what a bot did in between.
#[derive(Clone, Copy)]
pub struct Progress {
    at: Instant,
    moves: u64,
    chunks: u64,
    teleports: u64,
}

enum Reply {
    KeepAlive(i64),
    ChunkBatch,
    Teleport(CPlayerPosition),
    Use(BlockPos),
}

/// Uses the block at a position, like [`SUseItemOn`] with an empty hand.
struct UseBlock(BlockPos);

impl MultiVersionJavaPacket for UseBlock {
    fn to_id(version: JavaMinecraftVersion) -> i32 {
        SUseItemOn::to_id(version)
    }
}

impl ClientPacket for UseBlock {
    fn write_packet_data(
        &self,
        mut write: impl Write,
        version: &JavaMinecraftVersion,
    ) -> Result<(), WritingError> {
        write.write_var_int(&VarInt(0))?; // Main hand
        write.write_block_pos(&self.0, version)?;
        write.write_var_int(&VarInt(1))?; // Its upper face
        for _ in 0..3 {
            write.write_f32_be(0.5)?;
        }
        write.write_bool(false)?; // Not from inside of it
        write.write_bool(false)?; // Not at the world border
        write.write_var_int(&VarInt(0))
    }
}

impl Bot {
    pub async fn join(
        address: SocketAddr,
        name: String,
        view_distance: NonZero<u8>,
        movement: Movement,
    ) -> Result<Self, String> {
        let client =
            HeadlessBot::connect_with_view_distance(address, &name, view_distance.get() as i8)
                .await?;
        let HeadlessBot {
            mut reader,
            mut writer,
            position,
            yaw,
            pitch,
            ..
        } = client;
        let shared = Arc::new(Shared::default());
        *shared
            .position
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = position;
        let (replies, mut inbox) = mpsc::unbounded_channel();

        let incoming = replies.clone();
        let state = shared.clone();
        let read = tokio::spawn(async move {
            loop {
                match reader.get_raw_packet().await {
                    Ok(packet) => match handle_packet(&packet, &state) {
                        Ok(Some(reply)) => {
                            if incoming.send(reply).is_err() {
                                return;
                            }
                        }
                        Ok(None) => {}
                        Err(error) => return state.fail(error),
                    },
                    Err(error) => return state.fail(format!("connection lost: {error}")),
                }
            }
        });

        let state = shared.clone();
        let write = tokio::spawn(async move {
            let mut clock = interval(TICK);
            clock.set_missed_tick_behavior(MissedTickBehavior::Burst);
            let mut walk = Walk {
                start: position,
                step: 0,
            };
            loop {
                let sent = tokio::select! {
                    reply = inbox.recv() => match reply {
                        None => return,
                        Some(Reply::KeepAlive(keep_alive_id)) => {
                            send_framed_packet(&mut writer, &SKeepAlive { keep_alive_id }).await
                        }
                        Some(Reply::ChunkBatch) => {
                            let packet = SChunkBatch { chunks_per_tick: CHUNKS_PER_TICK };
                            send_framed_packet(&mut writer, &packet).await
                        }
                        Some(Reply::Teleport(teleport)) => {
                            walk = Walk { start: teleport.position, step: 0 };
                            let packet = SConfirmTeleport {
                                teleport_id: teleport.teleport_id,
                                position: teleport.position,
                                yaw,
                                pitch,
                            };
                            send_framed_packet(&mut writer, &packet).await
                        }
                        Some(Reply::Use(position)) => {
                            send_framed_packet(&mut writer, &UseBlock(position)).await
                        }
                    },
                    _ = clock.tick() => {
                        if state.moving.load(Relaxed) {
                            walk.step += 1;
                        }
                        let position = walk.position(movement);
                        *state.position.lock().unwrap_or_else(PoisonError::into_inner) = position;
                        state.moves.fetch_add(1, Relaxed);
                        let packet = SPlayerPosition { position, collision: 0 };
                        match send_framed_packet(&mut writer, &packet).await {
                            Ok(()) => send_framed_packet(&mut writer, &SClientTickEnd).await,
                            error => error,
                        }
                    }
                };
                if let Err(error) = sent {
                    return state.fail(error);
                }
            }
        });
        Ok(Self {
            name,
            view_distance,
            shared,
            replies,
            tasks: [read, write],
        })
    }

    /// Uses a block, for example a lever. It has to be close.
    pub fn use_block(&self, position: BlockPos) {
        // A lost connection is noticed elsewhere.
        let _ = self.replies.send(Reply::Use(position));
    }

    pub fn start_moving(&self) {
        self.shared.moving.store(true, Relaxed);
    }

    pub fn stop_moving(&self) {
        self.shared.moving.store(false, Relaxed);
    }

    pub fn position(&self) -> Vector3<f64> {
        self.shared.position()
    }

    pub fn failure(&self) -> Option<String> {
        self.shared
            .failure
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Chunks of the bot's view that the server has not sent.
    pub fn missing_chunks(&self) -> usize {
        let position = self.position();
        let center = Vector2::new(
            (position.x.floor() as i32) >> 4,
            (position.z.floor() as i32) >> 4,
        );
        let loaded = self
            .shared
            .loaded
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        Cylindrical::new(center, self.view_distance)
            .all_chunks_within()
            .filter(|chunk| !loaded.contains(&(chunk.x, chunk.y)))
            .count()
    }

    pub fn progress(&self) -> Progress {
        Progress {
            at: Instant::now(),
            moves: self.shared.moves.load(Relaxed),
            chunks: self.shared.chunks.load(Relaxed),
            teleports: self.shared.teleports.load(Relaxed),
        }
    }
}

impl Drop for Bot {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

impl Progress {
    pub const fn chunks_since(&self, earlier: &Self) -> u64 {
        self.chunks - earlier.chunks
    }

    /// Why the time since `earlier` does not count as a healthy client.
    pub fn problem_since(&self, earlier: &Self) -> Option<String> {
        const MIN_SHARE: f64 = 0.9;
        let expected = self.at.duration_since(earlier.at).as_secs_f64() / TICK.as_secs_f64();
        let moves = self.moves - earlier.moves;
        if (moves as f64) < expected * MIN_SHARE {
            return Some(format!("sent {moves} of {expected:.0} movements"));
        }
        let teleports = self.teleports - earlier.teleports;
        (teleports > 0).then(|| format!("was moved back {teleports} times"))
    }
}

struct Walk {
    start: Vector3<f64>,
    step: u64,
}

impl Walk {
    fn position(&self, movement: Movement) -> Vector3<f64> {
        const CIRCLE_TICKS: f64 = 60.0;
        const CIRCLE_RADIUS: f64 = 1.5;
        let mut position = self.start;
        match movement {
            Movement::Stand => {}
            Movement::Circle => {
                let (sin, cos) = (self.step as f64 / CIRCLE_TICKS * TAU).sin_cos();
                position.x += CIRCLE_RADIUS * sin;
                position.z += CIRCLE_RADIUS * (1.0 - cos);
            }
            Movement::Fly(speed) => position.x += speed * self.step as f64,
        }
        position
    }
}

fn handle_packet(packet: &RawPacket, state: &Shared) -> Result<Option<Reply>, String> {
    let version = CURRENT_MC_VERSION;
    let mut payload = &packet.payload[..];
    if packet.id == CChunkData::to_id(version) {
        // Only the position matters, and it comes first.
        let chunk = chunk_position(payload).ok_or("received a broken chunk packet")?;
        state.chunks.fetch_add(1, Relaxed);
        state
            .loaded
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(chunk);
        Ok(None)
    } else if packet.id == CUnloadChunk::to_id(version) {
        let chunk = CUnloadChunk::read(&mut payload, &version)
            .map_err(|error| format!("received a broken unload packet: {error}"))?;
        state
            .loaded
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&(chunk.x, chunk.z));
        Ok(None)
    } else if packet.id == CChunkBatchEnd::to_id(version) {
        Ok(Some(Reply::ChunkBatch))
    } else if packet.id == CKeepAlive::to_id(version) {
        let keep_alive = CKeepAlive::read(&mut payload, &version)
            .map_err(|error| format!("received a broken keep-alive packet: {error}"))?;
        Ok(Some(Reply::KeepAlive(keep_alive.keep_alive_id)))
    } else if packet.id == CPlayerPosition::to_id(version) {
        let teleport = CPlayerPosition::read(&mut payload, &version)
            .map_err(|error| format!("received a broken teleport packet: {error}"))?;
        state.teleports.fetch_add(1, Relaxed);
        Ok(Some(Reply::Teleport(teleport)))
    } else {
        Ok(None)
    }
}

fn chunk_position(payload: &[u8]) -> Option<(i32, i32)> {
    let (x, rest) = payload.split_first_chunk()?;
    let (z, _) = rest.split_first_chunk()?;
    Some((i32::from_be_bytes(*x), i32::from_be_bytes(*z)))
}
