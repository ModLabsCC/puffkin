//! Runs redstone more often than the rest of the game, for `puffkin:redstone_tick_rate`.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use puffkin_data::game_rules::GameRule;
use puffkin_profiler::scope::{self, Phase};
use puffkin_util::math::position::BlockPos;
use rustc_hash::FxHashSet;

use crate::server::tick_rate_manager::ServerTickRateManager;
use crate::world::World;

/// The rate without the rule, where every tick is one step.
pub const NORMAL_RATE: i64 = 20;
/// The part of a tick after which no extra step may end, so the game itself stays on time.
const TIME_LIMIT: f64 = 0.8;
/// How many ticks the reached rate is the average of.
const MEASURED_TICKS: usize = 100;

#[derive(Default)]
pub struct ExtraSteps {
    /// Grows by the rate every tick, and [`NORMAL_RATE`] of it is one step.
    due: AtomicI64,
    /// How many steps each of the last ticks had.
    measured: Mutex<VecDeque<u32>>,
    /// The sounds of this tick's extra steps, only while they run.
    sounds: Mutex<Option<FxHashSet<(u16, BlockPos)>>>,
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

    fn lock_sounds(&self) -> MutexGuard<'_, Option<FxHashSet<(u16, BlockPos)>>> {
        self.sounds.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Many steps in one tick would play the same sound many times at once.
    pub(crate) fn may_play(&self, sound: u16, position: BlockPos) -> bool {
        self.lock_sounds()
            .as_mut()
            .is_none_or(|played| played.insert((sound, position)))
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
            let _phase = scope::time(self.profiler_id, Phase::ScheduledTicks);
            let tick = Duration::from_nanos(manager.nanoseconds_per_tick().unsigned_abs());
            let limit = (!manager.is_sprinting()).then(|| tick.mul_f64(TIME_LIMIT));
            *self.extra_steps.lock_sounds() = Some(FxHashSet::default());
            self.handling_tick.store(true, Ordering::Relaxed);
            let mut last_step = Duration::ZERO;
            while i64::from(done) < due {
                let step_start = Instant::now();
                if limit.is_some_and(|limit| step_start - start + last_step > limit) {
                    break;
                }
                self.run_redstone_step();
                last_step = step_start.elapsed();
                done += 1;
            }
            self.handling_tick.store(false, Ordering::Relaxed);
            *self.extra_steps.lock_sounds() = None;
        }
        self.extra_steps.measure(done + 1);
    }

    fn run_redstone_step(self: &Arc<Self>) {
        let active_chunks = self
            .active_chunks
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let mut tick_data = std::mem::take(&mut *self.lock_tick_data());
        // Collected ticks leave their chunk, so it must stay loaded until they ran.
        let unloads = self.level.hold_unloads();
        self.level
            .collect_redstone_ticks(&mut tick_data, &active_chunks);
        self.run_block_ticks(&mut tick_data.block_ticks);
        drop(unloads);
        *self.lock_tick_data() = tick_data;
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
