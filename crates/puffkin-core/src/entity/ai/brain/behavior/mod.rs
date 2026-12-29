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
use super::memory::{MemoryConditions, MemoryModuleId, MemorySet, MemoryStatus, MemoryStore};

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
    fn entry_conditions(&self) -> MemoryConditions {
        MemoryConditions::default()
    }
    fn try_start(&mut self, tick: &mut BrainTick<'_>) -> bool;
    fn tick_or_stop(&mut self, tick: &mut BrainTick<'_>);
    fn do_stop(&mut self, tick: &mut BrainTick<'_>);
    fn debug_string(&self) -> String;
}

/// A behavior next to what decides whether it has a turn. Most of them have none, and then the
/// behavior itself isn't loaded.
pub struct BehaviorEntry {
    conditions: MemoryConditions,
    status: Status,
    behavior: Box<dyn BehaviorControl>,
}

impl BehaviorEntry {
    #[must_use]
    pub fn new(behavior: Box<dyn BehaviorControl>) -> Self {
        Self {
            conditions: behavior.entry_conditions(),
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
    pub fn may_start(&self, memories: &MemoryStore) -> bool {
        self.status == Status::Stopped && self.conditions.hold(memories)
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
    pub start_filter: StartFilter,
}

/// Remembers which behaviors of a group the memories let start, so that the others are not loaded
/// as long as the same memories have a value.
pub(super) struct StartFilter {
    registered: MemorySet,
    present: MemorySet,
    behaviors: u64,
}

impl Default for StartFilter {
    /// Lets everything through.
    fn default() -> Self {
        Self {
            registered: MemorySet::default(),
            present: MemorySet::default(),
            behaviors: u64::MAX,
        }
    }
}

impl StartFilter {
    /// All behaviors from the 64th on share a bit.
    fn bit(index: usize) -> u64 {
        1 << index.min(u64::BITS as usize - 1)
    }

    fn is_for(&self, memories: &MemoryStore) -> bool {
        self.present == memories.present() && self.registered == memories.registered()
    }

    /// Returns false if none of the behaviors may start.
    pub fn update(&mut self, behaviors: &[BehaviorEntry], memories: &MemoryStore) -> bool {
        if !self.is_for(memories) {
            let allowed = behaviors
                .iter()
                .enumerate()
                .filter(|(_, behavior)| behavior.conditions.hold(memories))
                .fold(0, |allowed, (index, _)| allowed | Self::bit(index));
            *self = Self {
                registered: memories.registered(),
                present: memories.present(),
                behaviors: allowed,
            };
        }
        self.behaviors != 0
    }

    /// False if the behavior cannot start. The memories can have changed since the update.
    pub fn allows(&self, index: usize, memories: &MemoryStore) -> bool {
        self.behaviors & Self::bit(index) != 0 || !self.is_for(memories)
    }
}

#[must_use]
pub fn required_memories_of(
    conditions: &[(MemoryModuleId, MemoryStatus)],
) -> Box<[MemoryModuleId]> {
    conditions.iter().map(|(id, _)| *id).collect()
}

#[cfg(test)]
mod tests {
    use rand::rngs::StdRng;
    use rand::{RngExt, SeedableRng};

    use super::super::memory::types;
    use super::*;

    #[test]
    fn the_filter_never_holds_back_a_behavior_that_can_start() {
        const IDS: [MemoryModuleId; 4] = [
            types::ADMIRING_ITEM.id(),
            types::BREEZE_LEAVING_WATER.id(),
            types::DANCING.id(),
            types::PLAY_DEAD_TICKS.id(),
        ];
        let mut random = StdRng::seed_from_u64(3);
        let toggle = |memories: &mut MemoryStore, index: usize| {
            memories.register(IDS[index]);
            if memories.has_value(IDS[index]) {
                memories.erase(IDS[index]);
                return;
            }
            match index {
                0 => memories.set(types::ADMIRING_ITEM, true),
                1 => memories.set(types::BREEZE_LEAVING_WATER, ()),
                2 => memories.set(types::DANCING, true),
                _ => memories.set(types::PLAY_DEAD_TICKS, 1),
            }
        };
        for count in [1, 5, 64, 80] {
            let behaviors: Vec<_> = (0..count)
                .map(|_| {
                    let conditions = (0..random.random_range(0..3))
                        .map(|_| {
                            let status = [
                                MemoryStatus::Registered,
                                MemoryStatus::ValuePresent,
                                MemoryStatus::ValueAbsent,
                            ][random.random_range(0..3)];
                            (IDS[random.random_range(0..IDS.len())], status)
                        })
                        .collect();
                    BehaviorEntry::new(Box::new(OneShot::new("Test", conditions, |_| true)))
                })
                .collect();
            let mut memories = MemoryStore::default();
            memories.register(IDS[0]);
            let mut filter = StartFilter::default();
            for _ in 0..200 {
                let any = filter.update(&behaviors, &memories);
                let can_start = |memories: &MemoryStore| {
                    let all = behaviors
                        .iter()
                        .map(|behavior| behavior.may_start(memories));
                    all.collect::<Vec<_>>()
                };
                let expected = can_start(&memories);
                assert_eq!(any, expected.contains(&true));
                for (index, expected) in expected.into_iter().enumerate().take(63) {
                    assert_eq!(filter.allows(index, &memories), expected);
                }
                // A behavior that started before the others can change the memories.
                toggle(&mut memories, random.random_range(0..IDS.len()));
                for (index, expected) in can_start(&memories).into_iter().enumerate() {
                    assert!(filter.allows(index, &memories) || !expected);
                }
            }
        }
    }
}
