//! Edits and requests that take longer than one tick.

use std::{
    collections::VecDeque,
    mem,
    sync::Arc,
    time::{Duration, Instant},
};

use puffkin_core::world::{
    World,
    bulk_edit::{ChangedChunks, ChunkEdit},
};
use puffkin_util::math::vector2::Vector2;

use crate::{Axiom, annotations::Annotations, markers::Markers};

/// Time for operations in one world and tick, so that large edits don't stop the server.
const OPERATION_TIME: Duration = Duration::from_millis(25);
/// Additional time for the light of edits.
const LIGHT_TIME: Duration = Duration::from_millis(10);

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
    axiom.with_world(world, |state| state.changes.add(world, chunk, edit));
}

pub fn tick(axiom: &Axiom, world: &Arc<World>) {
    let is_dark = axiom.with_world(world, |state| {
        state.spent = Duration::ZERO;
        state.changes.is_dark()
    });
    run(axiom, world);

    let lit = is_dark && world.finish_light(LIGHT_TIME);
    let limit = match axiom.config.max_chunk_sends_per_tick {
        0 => usize::MAX,
        limit => limit as usize,
    };
    axiom.with_world(world, |state| state.changes.send(world, lit, limit));
}
