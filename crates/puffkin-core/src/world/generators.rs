//! Generators of cobblestone, stone and basalt at a fixed speed, see [`World::set_generator_ticks`].

use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

use crossbeam::atomic::AtomicCell;
use puffkin_data::{Block, BlockStateId, fluid::Fluid};
use puffkin_util::math::{position::BlockPos, vector2::Vector2};
use rustc_hash::{FxHashMap, FxHashSet};

use super::World;
use crate::{block::fluid::lava::FlowingLava, plugin::block::generator_delay::GeneratorDelayEvent};

/// How long a place that makes stone waits for its water. It needs one delay to flow back.
const WATER_RETURN_TICKS: i64 = 2 * Fluid::WATER.flow.tick_delay as i64;
/// A place without a new block for this long is forgotten.
const FORGET_TICKS: i64 = 12_000;
const FORGET_INTERVAL: i64 = 1_200;

/// Where lava made a block.
struct Place {
    formed_at: i64,
    /// When the next block may come.
    ready_at: i64,
    /// Lava doesn't flow in before this, if it would make a block.
    waits_until: i64,
    /// Whether the block comes out of water, which has to be there first.
    needs_water: bool,
}

impl Place {
    /// Takes note of what is in the place now. Returns when to let the lava in, if it can flow.
    fn update(&mut self, state_id: BlockStateId, now: i64) -> Option<i64> {
        let has_water = state_id.to_block() == &Block::WATER;
        if !has_water && !state_id.to_state().is_air() {
            return None;
        }
        self.waits_until = if self.needs_water && !has_water {
            self.ready_at.max(now + WATER_RETURN_TICKS)
        } else {
            self.ready_at
        };
        Some(self.waits_until)
    }
}

#[derive(Default)]
struct Places {
    by_pos: FxHashMap<BlockPos, Place>,
    /// The places to let lava into, by tick.
    planned: BTreeMap<i64, Vec<BlockPos>>,
}

impl Places {
    fn update(&mut self, pos: &BlockPos, state_id: BlockStateId, now: i64) {
        if let Some(tick) = (self.by_pos.get_mut(pos)).and_then(|place| place.update(state_id, now))
        {
            self.planned.entry(tick).or_default().push(*pos);
        }
    }

    /// Takes the places that it is time for, always in the same order.
    fn take_due(&mut self, now: i64) -> Vec<BlockPos> {
        let later = self.planned.split_off(&(now + 1));
        let mut due: Vec<_> = (std::mem::replace(&mut self.planned, later).into_values())
            .flatten()
            .filter(|pos| (self.by_pos.get(pos)).is_some_and(|place| place.waits_until <= now))
            .collect();
        due.sort_unstable_by_key(|pos| (pos.0.y, pos.0.z, pos.0.x));
        due.dedup();
        due
    }
}

#[derive(Default)]
pub(super) struct Generators {
    /// What a plugin has set.
    ticks: AtomicCell<Option<u32>>,
    places: Mutex<Places>,
    /// Whether there is any place, so that other block changes don't need the lock.
    is_used: AtomicBool,
}

impl Generators {
    fn is_used(&self) -> bool {
        self.is_used.load(Ordering::Relaxed)
    }

    fn places(&self) -> MutexGuard<'_, Places> {
        self.places.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl World {
    /// Ticks between two blocks of a generator for cobblestone, stone or basalt. 0 is vanilla's
    /// way, where lava decides.
    #[must_use]
    pub fn generator_ticks(&self) -> u32 {
        self.generators.ticks.load().unwrap_or_else(|| {
            (self.server.upgrade()).map_or(0, |server| {
                server.advanced_config.world.fluids.generator_ticks
            })
        })
    }

    /// Changes [`Self::generator_ticks`] from the next block on. `None` goes back to the
    /// configuration.
    pub fn set_generator_ticks(&self, ticks: Option<u32>) {
        self.generators.ticks.store(ticks);
    }

    /// Call it after lava made a block there. `needs_water` is for one that comes out of water.
    pub(crate) fn start_generator_wait(self: &Arc<Self>, pos: &BlockPos, needs_water: bool) {
        let mut ticks = self.generator_ticks();
        if let Some(event) =
            self.plugin_event(|| GeneratorDelayEvent::new(self.clone(), *pos, ticks))
        {
            ticks = event.ticks;
        }
        if ticks == 0 {
            if self.generators.is_used() {
                self.generators.places().by_pos.remove(pos);
            }
            return;
        }
        let state_id = self.get_block_state_id(pos);
        let now = self.level.game_time();
        let ready_at = now + i64::from(ticks);
        let place = Place {
            formed_at: now,
            ready_at,
            waits_until: ready_at,
            needs_water,
        };
        let mut places = self.generators.places();
        places.by_pos.insert(*pos, place);
        // A plugin can have removed the block already.
        places.update(pos, state_id, now);
        self.generators.is_used.store(true, Ordering::Relaxed);
    }

    /// Whether the next block of a generator has to wait.
    pub(crate) fn is_generator_waiting(&self, pos: &BlockPos) -> bool {
        self.generators.is_used()
            && (self.generators.places().by_pos.get(pos))
                .is_some_and(|place| place.waits_until > self.level.game_time())
    }

    /// Plans the next block once the last one is gone. Call it after every block change.
    pub(super) fn update_generator(&self, pos: &BlockPos, state_id: BlockStateId) {
        if self.generators.is_used() {
            let now = self.level.game_time();
            self.generators.places().update(pos, state_id, now);
        }
    }

    pub(super) fn tick_generators(self: &Arc<Self>, active_chunks: &FxHashSet<Vector2<i32>>) {
        if !self.generators.is_used() {
            return;
        }
        let now = self.level.game_time();
        let mut places = self.generators.places();
        let due = places.take_due(now);
        if now % FORGET_INTERVAL == 0 {
            places
                .by_pos
                .retain(|_, place| now < place.ready_at.max(place.formed_at + FORGET_TICKS));
            let is_used = !places.by_pos.is_empty();
            self.generators.is_used.store(is_used, Ordering::Relaxed);
        }
        drop(places);
        for pos in due {
            // Lava that is not active flows on by itself later.
            let is_active = |pos: BlockPos| active_chunks.contains(&pos.chunk_position());
            if is_active(pos)
                && is_active(pos.north())
                && is_active(pos.south())
                && is_active(pos.west())
                && is_active(pos.east())
            {
                FlowingLava::generate_block(self, &pos);
            }
        }
    }
}
