//! Runs redstone more often than the rest of the game, for `puffkin:redstone_tick_rate`.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use puffkin_data::game_rules::GameRule;
use puffkin_profiler::scope::{self, Phase};
use puffkin_util::math::position::BlockPos;
use puffkin_world::level::Level;
use rustc_hash::FxHashSet;

use crate::block::entities::BlockEntity;
use crate::block::entities::hopper::HopperBlockEntity;
use crate::block::entities::piston::PistonBlockEntity;
use crate::server::tick_rate_manager::ServerTickRateManager;
use crate::world::World;

/// The rate without the rule, where every tick is one step.
pub const NORMAL_RATE: i64 = 20;
/// The part of a tick after which no extra step may end, so the game itself stays on time.
const TIME_LIMIT: f64 = 0.8;
/// How many ticks the reached rate is the average of.
const MEASURED_TICKS: usize = 100;
/// How long clients animate a moving block, vanilla `PistonMovingBlockEntity.TICKS_TO_EXTEND`.
const ANIMATION_TICKS: i64 = 2;
/// No piston looks at a block that is further away. It moves up to 12 by one.
const PISTON_REACH: i32 = 14;

#[derive(Default)]
pub struct ExtraSteps {
    /// Grows by the rate every tick, and [`NORMAL_RATE`] of it is one step.
    due: AtomicI64,
    /// How many steps each of the last ticks had.
    measured: Mutex<VecDeque<u32>>,
    /// Only while extra steps run.
    shown: Mutex<Option<Shown>>,
    /// Whether clients may not know all blocks as they are now.
    has_untold_blocks: AtomicBool,
    /// Whether a block event runs that clients don't hear of.
    is_event_hidden: AtomicBool,
    /// Blocks that arrived before clients finished their animation, and when these do.
    arrived: Mutex<Vec<(BlockPos, i64)>>,
}

/// What clients got from the extra steps of a tick. Many steps would show the same many times.
#[derive(Default)]
struct Shown {
    sounds: FxHashSet<(u16, BlockPos)>,
    block_events: FxHashSet<BlockPos>,
}

impl ExtraSteps {
    /// The number of extra steps in this tick.
    fn take_due(&self, rate: i64) -> i64 {
        let due = self.due.load(Ordering::Relaxed) + rate - NORMAL_RATE;
        self.due.store(due % NORMAL_RATE, Ordering::Relaxed);
        due / NORMAL_RATE
    }

    fn lock_measured(&self) -> MutexGuard<'_, VecDeque<u32>> {
        self.measured.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn measure(&self, steps: u32) {
        let mut measured = self.lock_measured();
        if measured.len() == MEASURED_TICKS {
            measured.pop_front();
        }
        measured.push_back(steps);
    }

    fn lock_shown(&self) -> MutexGuard<'_, Option<Shown>> {
        self.shown.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The same sound plays once per block in the extra steps of a tick.
    pub(crate) fn may_play(&self, sound: u16, position: BlockPos) -> bool {
        self.lock_shown()
            .as_mut()
            .is_none_or(|shown| shown.sounds.insert((sound, position)))
    }

    /// Clients work out themselves what a piston moves. While they don't hear of it, they need
    /// every block that changes, also those that vanilla doesn't send.
    pub(crate) fn is_event_hidden(&self) -> bool {
        self.is_event_hidden.load(Ordering::Relaxed)
    }
}

impl World {
    /// The redstone ticks per second that this world should have, in the unit of `/tick rate`.
    pub fn redstone_tick_rate(&self) -> i64 {
        let info = self.level_info.load();
        if info.is_game_rule_enabled(&GameRule::RedstoneTickRate) {
            info.game_rules.redstone_tick_rate
        } else {
            NORMAL_RATE
        }
    }

    /// What it had on average in the last ticks. Lower if the server could not keep up.
    pub fn reached_redstone_tick_rate(&self) -> f64 {
        let measured = self.extra_steps.lock_measured();
        if measured.is_empty() {
            return NORMAL_RATE as f64;
        }
        let steps: u32 = measured.iter().sum();
        f64::from(steps) / measured.len() as f64 * NORMAL_RATE as f64
    }

    /// Runs the steps that this tick needs besides its normal one. Those that don't fit into
    /// the tick are dropped, because catching up would only make the next one late. `start` is
    /// when the server's tick began.
    pub(crate) fn run_extra_redstone_steps(
        self: &Arc<Self>,
        manager: &ServerTickRateManager,
        start: Instant,
    ) {
        let due = self.extra_steps.take_due(self.redstone_tick_rate());
        let mut done = 0;
        if due > 0 {
            let tick = Duration::from_nanos(manager.nanoseconds_per_tick().unsigned_abs());
            let limit = (!manager.is_sprinting()).then(|| tick.mul_f64(TIME_LIMIT));
            *self.extra_steps.lock_shown() = Some(Shown::default());
            let hoppers = self
                .level
                .has_fast_machines()
                .then(|| self.active_hoppers());
            let mut last_step = Duration::ZERO;
            while i64::from(done) < due {
                let step_start = Instant::now();
                if limit.is_some_and(|limit| step_start - start + last_step > limit) {
                    break;
                }
                self.run_redstone_step(hoppers.as_deref());
                last_step = step_start.elapsed();
                done += 1;
            }
            *self.extra_steps.lock_shown() = None;
        }
        self.extra_steps.measure(done + 1);
    }

    /// Whether pistons, hoppers, droppers, dispensers and crafters follow the redstone clock.
    pub(crate) fn has_fast_machines(&self) -> bool {
        let info = self.level_info.load();
        info.is_game_rule_enabled(&GameRule::FastPistonsAndHoppers)
            && info.game_rules.fast_pistons_and_hoppers
    }

    /// The time of the clock that pistons and hoppers follow.
    #[must_use]
    pub fn machine_time(&self) -> i64 {
        if self.level.has_fast_machines() {
            self.level.redstone_time()
        } else {
            self.get_world_age()
        }
    }

    /// Adds a block that a piston moves.
    pub fn add_moving_block(&self, mut moving: PistonBlockEntity) {
        moving.shown_until =
            (!self.extra_steps.is_event_hidden()).then(|| self.get_world_age() + ANIMATION_TICKS);
        self.add_block_entity(Arc::new(moving));
    }

    /// Clients hear of the block at `position` only when their animation is over. Before that, it
    /// would push players aside who still ride on it.
    pub(crate) fn hold_arrived_block(&self, position: BlockPos, until: i64) {
        if until > self.get_world_age() && self.take_unsent_change(&position).is_some() {
            self.lock_arrived().push((position, until));
        }
    }

    /// Queues the held blocks for which `is_due` is true. Returns whether there are any.
    pub(crate) fn show_arrived_blocks(&self, is_due: impl Fn(&BlockPos, i64) -> bool) -> bool {
        let due: Vec<_> = self
            .lock_arrived()
            .extract_if(.., |(position, until)| is_due(position, *until))
            .collect();
        for (position, _) in &due {
            if let Some(state) = self.get_block_state_id_if_loaded(position) {
                self.register_block_change(*position, state);
            }
        }
        !due.is_empty()
    }

    /// Clients work out themselves what a piston at `piston` moves, so they need the blocks there.
    pub(crate) fn show_arrived_blocks_near(&self, piston: BlockPos) -> bool {
        self.show_arrived_blocks(|position, _| position.manhattan_distance(piston) <= PISTON_REACH)
    }

    fn lock_arrived(&self) -> MutexGuard<'_, Vec<(BlockPos, i64)>> {
        self.extra_steps
            .arrived
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn active_hoppers(self: &Arc<Self>) -> Vec<Arc<dyn BlockEntity>> {
        let active_chunks = self
            .active_chunks
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let mut hoppers = Self::active_block_entities(
            &self.ticking_block_entities,
            &active_chunks,
            |block_entity| block_entity.as_any().is::<HopperBlockEntity>(),
        );
        self.retain_tickable(&mut hoppers);
        hoppers
    }

    /// Runs a block event of an extra step. Returns whether clients should hear of it: once per
    /// block and tick, when it happened. Until then they need to know all blocks, or their
    /// piston moves others than ours.
    pub(crate) fn run_extra_block_event(
        &self,
        position: BlockPos,
        run: impl FnOnce() -> bool,
    ) -> bool {
        let steps = &self.extra_steps;
        let is_hidden = steps
            .lock_shown()
            .as_ref()
            .is_some_and(|shown| shown.block_events.contains(&position));
        if is_hidden {
            steps.has_untold_blocks.store(true, Ordering::Relaxed);
        } else if self.show_arrived_blocks_near(position)
            | steps.has_untold_blocks.swap(false, Ordering::Relaxed)
        {
            self.flush_block_updates();
        }
        steps.is_event_hidden.store(is_hidden, Ordering::Relaxed);
        let happened = run();
        steps.is_event_hidden.store(false, Ordering::Relaxed);
        if happened && !is_hidden {
            if let Some(shown) = steps.lock_shown().as_mut() {
                shown.block_events.insert(position);
            }
            return true;
        }
        false
    }

    /// One step in the order of a normal tick. `hoppers` tick with pistons and block events, if
    /// these follow the redstone clock.
    fn run_redstone_step(self: &Arc<Self>, hoppers: Option<&[Arc<dyn BlockEntity>]>) {
        let active_chunks = self
            .active_chunks
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let mut phase = scope::time(self.profiler_id, Phase::ScheduledTicks);
        self.handling_tick.store(true, Ordering::Relaxed);
        let mut tick_data = std::mem::take(&mut *self.lock_tick_data());
        // Collected ticks leave their chunk, so it must stay loaded until they ran.
        let unloads = self.level.hold_unloads();
        self.level
            .collect_redstone_ticks(&mut tick_data, &active_chunks);
        self.run_block_ticks(&mut tick_data.block_ticks);
        drop(unloads);
        *self.lock_tick_data() = tick_data;
        self.extra_steps
            .has_untold_blocks
            .store(true, Ordering::Relaxed);
        if hoppers.is_some() {
            self.run_block_events(true);
        }
        self.handling_tick.store(false, Ordering::Relaxed);

        if let Some(hoppers) = hoppers {
            phase.switch(Phase::BlockEntities);
            let mut moving_blocks: Vec<_> = self
                .live_moving_blocks(|chunk| Level::in_block_ticking_range(chunk, &active_chunks))
                .collect();
            if moving_blocks.is_empty() {
                self.tick_block_entities(hoppers);
            } else {
                self.retain_tickable(&mut moving_blocks);
                self.tick_block_entities(&[hoppers, &moving_blocks].concat());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn steps(rate: i64, ticks: usize) -> Vec<i64> {
        let extra = ExtraSteps::default();
        (0..ticks).map(|_| extra.take_due(rate)).collect()
    }

    #[test]
    fn extra_steps_spread_over_the_ticks() {
        assert_eq!(steps(20, 4), [0, 0, 0, 0]);
        assert_eq!(steps(30, 4), [0, 1, 0, 1]);
        assert_eq!(steps(40, 3), [1, 1, 1]);
        // Always 47 steps in a second.
        assert_eq!(steps(47, 20).iter().sum::<i64>(), 47 - 20);
        assert_eq!(steps(1000, 2), [49, 49]);
    }
}
