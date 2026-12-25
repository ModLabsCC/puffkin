use puffkin_core::entity::ai::brain::BrainTick;
use puffkin_core::entity::ai::brain::behavior::one_shot::OneShot;
use puffkin_core::entity::ai::brain::memory::{MemoryModuleId, MemoryStatus};

#[must_use]
pub fn create(
    predicate: impl Fn(&BrainTick<'_>) -> bool + Send + Sync + 'static,
    memory: MemoryModuleId,
) -> OneShot {
    OneShot::new(
        "EraseMemoryIf",
        vec![(memory, MemoryStatus::ValuePresent)],
        move |tick| {
            if predicate(tick) {
                tick.state.erase(memory);
                true
            } else {
                false
            }
        },
    )
}
