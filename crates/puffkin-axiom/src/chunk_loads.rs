//! Loads the chunks an operation needs.

use puffkin_core::world::World;
use puffkin_util::math::vector2::Vector2;
use tracing::warn;

/// `SetBlockBufferOperation.MAX_CHUNK_FUTURES`.
const MAX_HELD: usize = 256;
/// Ticks without a new chunk after which the rest is given up.
const PATIENCE: u32 = 600;

/// Chunks that are loaded a few at a time and stay loaded until they were used.
pub struct ChunkLoads {
    /// Not asked for yet, the next one last.
    waiting: Vec<Vector2<i32>>,
    held: Vec<Vector2<i32>>,
    idle_ticks: u32,
}

/// What an operation can do now.
pub enum Next {
    /// Use this chunk and pass it to [`World::release_chunk`].
    Chunk(Vector2<i32>),
    /// Wait for the next tick.
    Later,
    Done,
}

impl ChunkLoads {
    pub fn new(mut chunks: Vec<Vector2<i32>>) -> Self {
        chunks.sort_unstable_by_key(|chunk| (chunk.y, chunk.x));
        chunks.dedup();
        chunks.reverse();
        Self {
            waiting: chunks,
            held: Vec::new(),
            idle_ticks: 0,
        }
    }

    /// Finds a loaded chunk. Those that are not closer than `max_distance` to `center` are only
    /// used if they are loaded anyway.
    pub fn next(&mut self, world: &World, center: Vector2<i32>, max_distance: u32) -> Next {
        while self.held.len() < MAX_HELD
            && let Some(chunk) = self.waiting.pop()
        {
            let distance = chunk.x.abs_diff(center.x) + chunk.y.abs_diff(center.y);
            if distance < max_distance || world.level.is_chunk_loaded(&chunk) {
                world.hold_chunk(chunk);
                self.held.push(chunk);
            }
        }
        if let Some(index) = self
            .held
            .iter()
            .position(|chunk| world.level.is_chunk_loaded(chunk))
        {
            self.idle_ticks = 0;
            return Next::Chunk(self.held.remove(index));
        }
        if self.held.is_empty() {
            return Next::Done;
        }
        self.idle_ticks += 1;
        if self.idle_ticks < PATIENCE {
            return Next::Later;
        }
        warn!(
            "Gave up on {} chunks that Axiom needs because they don't load",
            self.held.len() + self.waiting.len()
        );
        self.cancel(world);
        Next::Done
    }

    /// Stops keeping chunks loaded.
    pub fn cancel(&mut self, world: &World) {
        self.waiting.clear();
        for chunk in self.held.drain(..) {
            world.release_chunk(chunk);
        }
    }
}
