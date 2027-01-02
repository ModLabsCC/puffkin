//! Runtime light engine: re-derives light around block changes in the running world.

use crate::chunk::palette::BlockPalette;
use crate::level::Level;
use crate::lighting::chunk_access::{ChunkCursor, LockedChunk, VerticalInChunk};
use crate::lighting::provider::{BlockLightProvider, LightProvider, SkyLightProvider};
use crossbeam::queue::SegQueue;
use puffkin_config::lighting::LightingEngineConfig;
use puffkin_data::BlockDirection;
use puffkin_data::BlockStateId;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
use rustc_hash::{FxBuildHasher, FxHashSet};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

mod block;
mod sky;
#[cfg(test)]
mod tests;

/// One `drain_queued` slice per `ServerLevel.tick`. Vanilla `LightEngine.runLightUpdates`
/// empties the queues; `ThreadedLevelLightEngine` does that on the light thread.
/// Leftover is visible as delayed shadows after mining, placing, or a chunk-border sky refill.
const LIGHT_UPDATES_PER_PASS: i32 = 16_384;

/// Vanilla `LightEngine.MIN_QUEUE_SIZE`, what `blockNodesToCheck` trims back to.
const SEEN_RETAINED_CAPACITY: usize = 512;

/// Entries an empty flood queue keeps room for. Enough for the edge of a few dozen torch lights.
const QUEUE_RETAINED_CAPACITY: usize = 4096;

/// A queued increase. Vanilla `LightEngine.QueueEntry` without the direction bits.
#[derive(Clone, Copy)]
struct Increase {
    level: u8,
    /// Vanilla `FLAG_INCREASE_FROM_EMISSION`: the cell's own emission, written when the entry
    /// is popped, so the decreases queued before it cannot zero it again.
    from_emission: bool,
}

impl Increase {
    /// Spreads the light already stored in the cell.
    const fn stored(level: u8) -> Self {
        Self {
            level,
            from_emission: false,
        }
    }

    /// Vanilla `QueueEntry.increaseLightFromEmission`: the cell emits `level`, which is not
    /// stored yet.
    const fn emission(level: u8) -> Self {
        Self {
            level,
            from_emission: true,
        }
    }
}

/// One propagation step for a popped queue entry.
type Propagate<T> = fn(&mut LayerQueues, &mut ChunkCursor, &BlockPos, T);

/// What is left to spread in one light layer. Vanilla `LightEngine.decreaseQueue` and
/// `increaseQueue`.
struct LayerQueues {
    decrease: VecDeque<(BlockPos, u8)>,
    increase: VecDeque<(BlockPos, Increase)>,
}

impl LayerQueues {
    const fn new() -> Self {
        Self {
            decrease: VecDeque::new(),
            increase: VecDeque::new(),
        }
    }

    fn is_empty(&self) -> bool {
        self.decrease.is_empty() && self.increase.is_empty()
    }

    /// Alternates the decrease and the increase queue until both are empty or the budget is
    /// spent.
    fn drain(
        &mut self,
        cursor: &mut ChunkCursor,
        budget: &mut i32,
        propagate_decrease: Propagate<u8>,
        propagate_increase: Propagate<Increase>,
    ) {
        while *budget > 0 && !self.is_empty() {
            while *budget > 0
                && let Some((pos, level)) = self.decrease.pop_front()
            {
                *budget -= 1;
                propagate_decrease(self, cursor, &pos, level);
            }
            while *budget > 0
                && let Some((pos, entry)) = self.increase.pop_front()
            {
                *budget -= 1;
                propagate_increase(self, cursor, &pos, entry);
            }
        }
        if self.is_empty() {
            self.decrease.shrink_to(QUEUE_RETAINED_CAPACITY);
            self.increase.shrink_to(QUEUE_RETAINED_CAPACITY);
        }
    }

    /// Vanilla `LightEngine.propagateIncrease`. Neighbours whose new level is above
    /// `last_level` spread it further.
    fn propagate_increase<P: LightProvider>(
        &mut self,
        cursor: &mut ChunkCursor,
        pos: &BlockPos,
        entry: Increase,
        last_level: u8,
    ) {
        let raised = visit_neighbors(
            cursor,
            pos,
            |own| {
                let (chunk, cell) = own?;
                increase_source::<P>(chunk, cell, entry)
            },
            |chunk, cell, dir, (level, from)| chunk.raise::<P>(cell, from, dir, level),
        );
        for (dir, level) in BlockDirection::all().into_iter().zip(raised) {
            if let Some(level) = level
                && level > last_level
            {
                self.increase
                    .push_back((pos.offset(dir.to_offset()), Increase::stored(level)));
            }
        }
    }
}

/// Vanilla `LightEngine.propagateIncreases`: the level an increase spreads and the block it
/// spreads from, or `None` when the cell has moved off the queued level since, so the entry
/// is stale. A newer entry covers a cell that rose, and a cell a decrease zeroed has nothing
/// left to spread.
fn increase_source<P: LightProvider>(
    chunk: &mut LockedChunk,
    cell: VerticalInChunk,
    entry: Increase,
) -> Option<(u8, BlockStateId)> {
    let mut stored = chunk.level::<P>(cell);
    let state_id = chunk.state_id(cell);
    if entry.from_emission && stored < entry.level {
        // Vanilla drains every queue in one run, so its emitter is still there. The budget
        // can carry this entry into a later tick, after the emitter is gone.
        if crate::lighting::luminance_of(state_id) < entry.level {
            return None;
        }
        if !chunk.set_level::<P>(cell, entry.level) {
            return None;
        }
        stored = entry.level;
    }
    (stored == entry.level).then_some((stored, state_id))
}

/// Runs `visit` for the six neighbours of `pos` that sit in a loaded chunk and returns what it
/// gave for each, in the order of [`BlockDirection::all`].
///
/// `start` runs first and gets the cell at `pos`, unless its chunk is not loaded. Its result goes
/// to every `visit`, and `None` ends the step. Most neighbours are in the chunk of `pos`, so
/// they share its lock.
///
/// Vanilla treats a missing chunk as `Blocks.BEDROCK` (opaque); skipping it here means a write
/// that cannot land never re-queues, stay bright or dark until the neighbour loads.
fn visit_neighbors<S: Copy, R: Copy>(
    cursor: &mut ChunkCursor,
    pos: &BlockPos,
    start: impl Fn(Option<(&mut LockedChunk, VerticalInChunk)>) -> Option<S>,
    visit: impl Fn(&mut LockedChunk, VerticalInChunk, BlockDirection, S) -> Option<R>,
) -> [Option<R>; 6] {
    let mut results = [None; 6];
    let (own_chunk, own_relative) = pos.chunk_and_chunk_relative_position();
    let width = 0..BlockPalette::SIZE as i32;
    let is_inside =
        |relative: &Vector3<i32>| width.contains(&relative.x) && width.contains(&relative.z);
    let neighbors = || {
        BlockDirection::all()
            .into_iter()
            .map(|dir| (dir, own_relative.add(&dir.to_offset())))
    };

    let started = cursor
        .with_chunk(own_chunk, |chunk| {
            let cell = chunk.cell(&own_relative);
            let started = start(Some((chunk, cell)))?;
            for ((dir, relative), result) in neighbors().zip(&mut results) {
                if is_inside(&relative) {
                    let cell = chunk.cell(&relative);
                    *result = visit(chunk, cell, dir, started);
                }
            }
            Some(started)
        })
        .unwrap_or_else(|| start(None));
    let Some(started) = started else {
        return results;
    };
    for ((dir, relative), result) in neighbors().zip(&mut results) {
        if !is_inside(&relative) {
            let (chunk_pos, relative) = pos
                .offset(dir.to_offset())
                .chunk_and_chunk_relative_position();
            *result = cursor
                .with_chunk(chunk_pos, |chunk| {
                    let cell = chunk.cell(&relative);
                    visit(chunk, cell, dir, started)
                })
                .flatten();
        }
    }
    results
}

struct Flood {
    block: LayerQueues,
    sky: LayerQueues,
    /// The positions [`DynamicLightEngine::check_pending_nodes`] has seen, kept between drains
    /// so a drain does not allocate a set.
    seen: FxHashSet<BlockPos>,
    /// See [`DynamicLightEngine::report_changes`].
    changed: FxHashSet<Vector3<i32>>,
}

pub struct DynamicLightEngine {
    /// Positions whose light has to be re-derived. Vanilla `LightEngine.blockNodesToCheck`
    nodes_to_check: SegQueue<BlockPos>,
    /// Serialises the flood, and only the flood: two concurrent [`Self::drain_queued`]
    /// would ping-pong between the decrease and the increase loop and never settle.
    flood: Mutex<Flood>,
    /// See [`Self::report_changes`].
    reports_changes: AtomicBool,
}

impl DynamicLightEngine {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            nodes_to_check: SegQueue::new(),
            flood: Mutex::new(Flood {
                block: LayerQueues::new(),
                sky: LayerQueues::new(),
                seen: FxHashSet::with_hasher(FxBuildHasher),
                changed: FxHashSet::with_hasher(FxBuildHasher),
            }),
            reports_changes: AtomicBool::new(false),
        }
    }

    fn lock_flood(&self) -> MutexGuard<'_, Flood> {
        self.flood
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Whether the light of every queued position has been re-derived.
    #[must_use]
    pub fn is_idle(&self) -> bool {
        let flood = self.lock_flood();
        self.nodes_to_check.is_empty() && flood.block.is_empty() && flood.sky.is_empty()
    }

    /// From now on, [`Self::take_changes`] returns the sections whose light changed.
    pub fn report_changes(&self) {
        self.reports_changes.store(true, Ordering::Relaxed);
    }

    /// The chunk sections whose light changed since the last time. None before all of it is up to
    /// date.
    pub fn take_changes(&self) -> FxHashSet<Vector3<i32>> {
        let mut flood = self.lock_flood();
        if !self.nodes_to_check.is_empty() || !flood.block.is_empty() || !flood.sky.is_empty() {
            return FxHashSet::default();
        }
        std::mem::take(&mut flood.changed)
    }

    /// Vanilla `Level.setBlock` -> `LightEngine.checkBlock`: enqueue only, lock-free
    /// (see [`Self::flood`]). Flood is [`Self::drain_queued`].
    pub fn update_lighting_at(&self, pos: BlockPos) {
        self.nodes_to_check.push(pos);
    }

    /// Re-derives the light at every position queued since the last drain, each one once.
    /// Budgeted like the flood passes. A bulk edit or sky refill can queue far more than
    /// one tick should re-derive in a single `World::tick`, so the rest carries over as
    /// leftover rather than being drained unconditionally.
    fn check_pending_nodes(&self, cursor: &mut ChunkCursor, budget: &mut i32, flood: &mut Flood) {
        let config = cursor.level.lighting_config;
        let has_skylight = cursor.level.world_gen.load().dimension().has_skylight;
        while *budget > 0 {
            let Some(pos) = self.nodes_to_check.pop() else {
                break;
            };
            if !flood.seen.insert(pos) {
                continue;
            }
            *budget -= 1;
            match config {
                LightingEngineConfig::Default => {
                    // Block light needs its luminance, sky light its opacity, and nothing in
                    // between changes the block.
                    let state = cursor.block_state(&pos);
                    flood.block.check_block_node(cursor, pos, state);
                    // Must run before the sky pass: it reads the cut height this may invalidate.
                    Self::refresh_sky_cut_after_change(cursor, &pos);
                    if has_skylight {
                        flood.sky.check_sky_node(cursor, pos, state);
                    }
                }
                // Puffkin config, not vanilla: whole world fullbright / pitch black.
                LightingEngineConfig::Full | LightingEngineConfig::Dark => {
                    let level = if config == LightingEngineConfig::Full {
                        15
                    } else {
                        0
                    };
                    cursor.set_block_light(&pos, level);
                    Self::refresh_sky_cut_after_change(cursor, &pos);
                    cursor.set_sky_light(&pos, level);
                }
            }
        }
    }

    /// Vanilla `LightEngine.runLightUpdates`. One budgeted slice per tick so a sky
    /// refill into newly loaded chunks cannot dump the leftover onto the first `setBlock`.
    pub fn drain_queued(&self, level: &Arc<Level>) {
        let mut flood = self.lock_flood();
        if self.nodes_to_check.is_empty() && flood.block.is_empty() && flood.sky.is_empty() {
            return;
        }
        let mut budget = LIGHT_UPDATES_PER_PASS;
        // One cursor for the whole pass: consecutive queue entries almost always
        // sit in the same chunk, so the hit rate climbs well beyond what a single
        // operation on its own could reach.
        let mut cursor = ChunkCursor::new(level);
        let reports_changes = self.reports_changes.load(Ordering::Relaxed);
        cursor.changed = reports_changes.then(|| std::mem::take(&mut flood.changed));
        self.check_pending_nodes(&mut cursor, &mut budget, &mut flood);
        // Vanilla trims `blockNodesToCheck` back to 512 after a burst.
        flood.seen.clear();
        flood.seen.shrink_to(SEEN_RETAINED_CAPACITY);
        flood.block.drain(
            &mut cursor,
            &mut budget,
            LayerQueues::propagate_block_light_decrease,
            |queues, cursor, pos, entry| {
                queues.propagate_increase::<BlockLightProvider>(cursor, pos, entry, 1);
            },
        );
        flood.sky.drain(
            &mut cursor,
            &mut budget,
            LayerQueues::propagate_sky_light_decrease,
            |queues, cursor, pos, entry| {
                queues.propagate_increase::<SkyLightProvider>(cursor, pos, entry, 0);
            },
        );
        if let Some(changed) = cursor.changed {
            flood.changed = changed;
        }
    }

    // Public API for querying light levels. These methods are synchronous and may block if the
    // chunk is not loaded.

    pub fn get_block_light_level(&self, level: &Arc<Level>, position: &BlockPos) -> Option<u8> {
        ChunkCursor::new(level).block_light(position)
    }

    pub fn get_sky_light_level(&self, level: &Arc<Level>, position: &BlockPos) -> u8 {
        ChunkCursor::new(level).sky_light(position)
    }

    /// `Err` if the write cannot land (chunk not loaded or Y outside the
    /// chunk height).
    pub fn set_block_light_level(
        &self,
        level: &Arc<Level>,
        position: &BlockPos,
        light_level: u8,
    ) -> Result<(), String> {
        if ChunkCursor::new(level).set_block_light(position, light_level) {
            Ok(())
        } else {
            Err("chunk not loaded or Y outside chunk height".to_string())
        }
    }

    pub fn set_sky_light_level(
        &self,
        level: &Arc<Level>,
        position: &BlockPos,
        light_level: u8,
    ) -> Result<(), String> {
        if ChunkCursor::new(level).set_sky_light(position, light_level) {
            Ok(())
        } else {
            Err("chunk not loaded or Y outside chunk height".to_string())
        }
    }
}

impl Default for DynamicLightEngine {
    fn default() -> Self {
        Self::new()
    }
}
