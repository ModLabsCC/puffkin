//! Spawner rules that the block drops share with the block.

use crate::world::World;
use puffkin_util::math::position::BlockPos;
use std::sync::Arc;

pub fn spawn_after_break(world: &Arc<World>, position: &BlockPos) {
    let random = world.random();
    let xp_count = 15 + random.next_bounded_i32(15) + random.next_bounded_i32(15);
    if world.level_info.load().game_rules.block_drops {
        crate::block::pop_experience(world, position, position.to_centered_f64(), xp_count);
    }
}
