//! What bone meal grows.

use crate::world::World;
use puffkin_data::item_stack::ItemStack;
use puffkin_util::math::position::BlockPos;
use std::sync::Arc;

pub fn grow_crop(stack: &mut ItemStack, world: &Arc<World>, pos: &BlockPos) -> bool {
    let (block, state) = world.get_block_and_state(pos);
    if world.block_registry.bone_meal(block, world, pos, state.id) {
        stack.decrement(1);
        if stack.item_count == 0 {
            stack.clear();
        }
        true
    } else {
        false
    }
}
