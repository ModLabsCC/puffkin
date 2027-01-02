use puffkin_data::Block;

use puffkin_core::block::common::bell::ring_bell;
use puffkin_core::entity::ai::brain::behavior::one_shot::OneShot;
use puffkin_core::entity::ai::brain::memory::{MemoryStatus, types};

const BELL_RING_CHANCE: f32 = 0.95;
const RING_BELL_FROM_DISTANCE: i32 = 3;

#[must_use]
pub fn create() -> OneShot {
    OneShot::new(
        "RingBell",
        vec![(types::MEETING_POINT.id(), MemoryStatus::ValuePresent)],
        |tick| {
            if tick.world.random().next_f32() <= BELL_RING_CHANCE {
                return false;
            }
            let Some(meeting_point) = tick.state.get(types::MEETING_POINT).copied() else {
                return false;
            };
            let pos = meeting_point.pos;
            if pos.squared_distance(&tick.mob.get_entity().block_pos.load())
                < RING_BELL_FROM_DISTANCE * RING_BELL_FROM_DISTANCE
                && tick.world.get_block(&pos).works_like(&Block::BELL)
            {
                let body = tick.world.get_entity_by_id(tick.mob.get_entity().entity_id);
                ring_bell(pos, tick.world, None, body);
            }
            true
        },
    )
}
