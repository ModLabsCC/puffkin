pub mod do_nothing;
pub mod gate;
pub mod one_shot;
pub mod shuffling_list;
pub mod timed;

pub use do_nothing::DoNothing;
pub use gate::{GateBehavior, OrderPolicy, RunningPolicy, run_one, run_one_with_conditions};
pub use one_shot::{OneShot, Trigger};
pub use shuffling_list::ShufflingList;
pub use timed::{Behavior, DEFAULT_DURATION, Timed};

use std::sync::Arc;

use super::BrainTick;
use super::memory::position_tracker::PositionTracker;
use super::memory::{MemoryModuleId, MemorySet, MemoryStatus};

pub type PositionGetter = fn(&mut BrainTick<'_>) -> Option<Arc<dyn PositionTracker>>;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    Stopped,
    Running,
}

pub trait BehaviorControl: Send + Sync {
    fn status(&self) -> Status;
    fn required_memories(&self) -> &[MemoryModuleId];
    /// Conditions without which [`Self::try_start`] returns false and does nothing else. They must
    /// stay the same.
    fn entry_conditions(&self) -> &[(MemoryModuleId, MemoryStatus)] {
        &[]
    }
    fn try_start(&mut self, tick: &mut BrainTick<'_>) -> bool;
    fn tick_or_stop(&mut self, tick: &mut BrainTick<'_>);
    fn do_stop(&mut self, tick: &mut BrainTick<'_>);
    fn debug_string(&self) -> String;
}

/// A behavior next to what decides whether it has a turn. Most of them have none, and then the
/// behavior itself isn't loaded.
pub struct BehaviorEntry {
    present: MemorySet,
    absent: MemorySet,
    status: Status,
    behavior: Box<dyn BehaviorControl>,
}

impl BehaviorEntry {
    #[must_use]
    pub fn new(behavior: Box<dyn BehaviorControl>) -> Self {
        let mut present = MemorySet::default();
        let mut absent = MemorySet::default();
        for (id, status) in behavior.entry_conditions() {
            match status {
                MemoryStatus::ValuePresent => present.insert(*id),
                MemoryStatus::ValueAbsent => absent.insert(*id),
                MemoryStatus::Registered => {}
            }
        }
        Self {
            present,
            absent,
            status: behavior.status(),
            behavior,
        }
    }

    #[must_use]
    pub const fn status(&self) -> Status {
        self.status
    }

    /// Whether the behavior is stopped and [`Self::try_start`] could do anything.
    #[must_use]
    pub fn may_start(&self, memories: MemorySet) -> bool {
        self.status == Status::Stopped
            && memories.contains_all(self.present)
            && !memories.contains_any(self.absent)
    }

    pub fn try_start(&mut self, tick: &mut BrainTick<'_>) -> bool {
        let started = self.behavior.try_start(tick);
        self.status = self.behavior.status();
        started
    }

    pub fn tick_or_stop(&mut self, tick: &mut BrainTick<'_>) {
        self.behavior.tick_or_stop(tick);
        self.status = self.behavior.status();
    }

    pub fn do_stop(&mut self, tick: &mut BrainTick<'_>) {
        self.behavior.do_stop(tick);
        self.status = self.behavior.status();
    }

    #[must_use]
    pub fn debug_string(&self) -> String {
        self.behavior.debug_string()
    }
}

/// The behaviors with the same priority and activity.
pub(super) struct ActivityBehaviors {
    pub priority: i32,
    pub activity: puffkin_data::environment_attribute::Activity,
    pub behaviors: Vec<BehaviorEntry>,
    /// False when none of them runs.
    pub may_be_running: bool,
}

#[must_use]
pub fn required_memories_of(
    conditions: &[(MemoryModuleId, MemoryStatus)],
) -> Box<[MemoryModuleId]> {
    conditions.iter().map(|(id, _)| *id).collect()
}
