use puffkin_util::math::position::BlockPos;
use puffkin_util::random::RandomSource;

use crate::ai::brain::behavior::utils;
use puffkin_core::entity::ai::brain::behavior::one_shot::OneShot;
use puffkin_core::entity::ai::brain::memory::{MemoryModuleType, MemoryStatus, types};

fn get_nearby_pos(random: &RandomSource, pos: BlockPos) -> BlockPos {
    let dx = random.next_bounded_i32(3) - 1;
    let dz = random.next_bounded_i32(3) - 1;
    BlockPos::new(pos.0.x + dx, pos.0.y, pos.0.z + dz)
}

#[must_use]
pub fn create(
    memory: MemoryModuleType<BlockPos>,
    close_enough_dist: i32,
    speed_modifier: f32,
) -> OneShot {
    let max_dist_sq = close_enough_dist * close_enough_dist;
    OneShot::new(
        "GoToTargetLocation",
        vec![
            (memory.id(), MemoryStatus::ValuePresent),
            (types::ATTACK_TARGET.id(), MemoryStatus::ValueAbsent),
            (types::WALK_TARGET.id(), MemoryStatus::ValueAbsent),
            (types::LOOK_TARGET.id(), MemoryStatus::Registered),
        ],
        move |tick| {
            let Some(&location) = tick.state.get(memory) else {
                return false;
            };
            let body_pos = tick.mob.get_entity().block_pos.load();
            if body_pos.squared_distance(&location) >= max_dist_sq {
                let target = get_nearby_pos(tick.world.random(), location);
                utils::set_walk_and_look_target_memories_to_block(
                    tick.state,
                    target,
                    speed_modifier,
                    close_enough_dist,
                );
            }
            true
        },
    )
}
