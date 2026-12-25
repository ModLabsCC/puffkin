use puffkin_core::entity::ai::brain::BrainTick;
use puffkin_core::entity::ai::brain::behavior::one_shot::OneShot;
use puffkin_core::entity::ai::brain::memory::{MemoryModuleType, MemoryStatus, MemoryValue};

#[must_use]
pub fn create<T: MemoryValue + Clone>(
    predicate: impl Fn(&BrainTick<'_>) -> bool + Send + Sync + 'static,
    source: MemoryModuleType<T>,
    target: MemoryModuleType<T>,
    min_ticks: i32,
    max_ticks: i32,
) -> OneShot {
    OneShot::new(
        "CopyMemoryWithExpiry",
        vec![
            (source.id(), MemoryStatus::ValuePresent),
            (target.id(), MemoryStatus::ValueAbsent),
        ],
        move |tick| {
            if !predicate(tick) {
                return false;
            }
            let Some(value) = tick.state.get(source).cloned() else {
                return false;
            };
            let expiry = i64::from(tick.world.random().next_inbetween_i32(min_ticks, max_ticks));
            tick.state.set_with_expiry(target, value, expiry);
            true
        },
    )
}
