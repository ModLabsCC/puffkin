use puffkin_core::entity::ai::brain::BrainTick;
use puffkin_core::entity::ai::brain::memory::MemoryModuleId;
use puffkin_core::entity::ai::brain::sensing::Sensor;

pub struct DummySensor;

impl Sensor for DummySensor {
    fn requires(&self) -> &'static [MemoryModuleId] {
        &[]
    }

    fn do_tick(&mut self, _tick: &mut BrainTick<'_>) {}
}
