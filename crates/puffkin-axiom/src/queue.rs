//! Edits and requests that take longer than one tick, and the chunks they changed.

use std::{
    collections::VecDeque,
    mem,
    sync::Arc,
    time::{Duration, Instant},
};

use puffkin_core::world::{World, bulk_edit::ChunkEdit};
use puffkin_util::math::vector2::Vector2;
use rustc_hash::FxHashSet;

use crate::{Axiom, annotations::Annotations, markers::Markers};

/// Time for operations in one world and tick, so that large edits don't stop the server.
const OPERATION_TIME: Duration = Duration::from_millis(25);
/// Additional time for the light of edits.
const LIGHT_TIME: Duration = Duration::from_millis(10);
/// Light is sent after this many ticks, even if some is still missing.
const LIGHT_DELAY: u32 = 100;

/// Work on many chunks.
pub trait Operation: Send {
    /// Works until the deadline, but at least a bit. Returns whether everything is done.
    fn run(&mut self, axiom: &Axiom, world: &Arc<World>, deadline: Instant) -> bool;
}

/// What Axiom has to do in one world.
#[derive(Default)]
pub struct WorldState {
    /// One after the other, because later ones can depend on earlier ones.
    operations: VecDeque<Box<dyn Operation>>,
    /// Whether one of them runs right now.
    running: bool,
    /// Time they already took this tick.
    spent: Duration,
    changes: ChangedChunks,
    /// Whether the weather was paused at the last look.
    pub weather_paused: Option<bool>,
    /// The markers that players in this world know.
    pub markers: Markers,
    /// `None` until a player needs them.
    pub annotations: Option<Annotations>,
}

/// Chunks the clients have to get again.
#[derive(Default)]
struct ChangedChunks {
    blocks: FxHashSet<Vector2<i32>>,
    /// Their light is out of date. They stay loaded until it is not.
    dark: FxHashSet<Vector2<i32>>,
    dark_ticks: u32,
    light: FxHashSet<Vector2<i32>>,
}

/// Starts an operation, right away if no other one is waiting.
pub fn add(axiom: &Axiom, world: &Arc<World>, operation: Box<dyn Operation>) {
    let has_time = axiom.with_world(world, |state| {
        state.operations.push_back(operation);
        state.spent < OPERATION_TIME
    });
    if has_time {
        run(axiom, world);
    }
}

fn run(axiom: &Axiom, world: &Arc<World>) {
    let started = Instant::now();
    let Some((mut operations, deadline)) = axiom.with_world(world, |state| {
        if state.running || state.operations.is_empty() {
            return None;
        }
        state.running = true;
        let time = OPERATION_TIME.saturating_sub(state.spent);
        Some((mem::take(&mut state.operations), started + time))
    }) else {
        return;
    };
    while let Some(operation) = operations.front_mut() {
        if !operation.run(axiom, world, deadline) {
            break;
        }
        operations.pop_front();
        if Instant::now() >= deadline {
            break;
        }
    }
    axiom.with_world(world, |state| {
        operations.append(&mut state.operations);
        state.operations = operations;
        state.running = false;
        state.spent += started.elapsed();
    });
}

/// Sends a chunk again after an edit.
pub fn chunk_changed(axiom: &Axiom, world: &World, chunk: Vector2<i32>, edit: ChunkEdit) {
    let hold = axiom.with_world(world, |state| {
        state.changes.blocks.insert(chunk);
        edit.light && state.changes.dark.insert(chunk)
    });
    if hold {
        world.hold_chunk(chunk);
    }
}

pub fn tick(axiom: &Axiom, world: &Arc<World>) {
    let is_dark = axiom.with_world(world, |state| {
        state.spent = Duration::ZERO;
        !state.changes.dark.is_empty()
    });
    run(axiom, world);

    let lit = is_dark && update_light(world);
    let limit = match axiom.config.max_chunk_sends_per_tick {
        0 => usize::MAX,
        limit => limit as usize,
    };
    let (blocks, light, released) = axiom.with_world(world, |state| {
        let changes = &mut state.changes;
        let mut released = Vec::new();
        if is_dark {
            changes.dark_ticks += 1;
        }
        if lit || changes.dark_ticks >= LIGHT_DELAY {
            released.extend(changes.dark.drain());
            changes.dark_ticks = 0;
            // Light reaches into the chunks around an edit.
            changes.light.extend(released.iter().flat_map(|chunk| {
                (-1..=1).flat_map(move |x| {
                    (-1..=1).map(move |z| Vector2::new(chunk.x + x, chunk.y + z))
                })
            }));
        }
        let blocks = take(&mut changes.blocks, limit);
        let light = take(&mut changes.light, limit - blocks.len());
        (blocks, light, released)
    });
    for chunk in blocks {
        world.resend_chunk(chunk);
    }
    for chunk in light {
        world.send_chunk_light(chunk);
    }
    for chunk in released {
        world.release_chunk(chunk);
    }
}

fn take(chunks: &mut FxHashSet<Vector2<i32>>, limit: usize) -> Vec<Vector2<i32>> {
    let taken: Vec<_> = chunks.iter().copied().take(limit).collect();
    for chunk in &taken {
        chunks.remove(chunk);
    }
    taken
}

/// Returns whether the light of the world is up to date.
fn update_light(world: &World) -> bool {
    let engine = &world.level.light_engine;
    let started = Instant::now();
    while !engine.is_idle() && started.elapsed() < LIGHT_TIME {
        engine.drain_queued(&world.level);
    }
    engine.is_idle()
}
