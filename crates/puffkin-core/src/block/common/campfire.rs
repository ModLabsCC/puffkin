//! Campfire rules that hives and potions share with the block.

use crate::world::World;
use puffkin_data::{
    Block, BlockStateId,
    block_properties::CampfireLikeProperties,
    tag::{self, Taggable},
};
use puffkin_util::math::{boundingbox::BoundingBox, position::BlockPos, vector3::Vector3};

pub const SMOKE_DISTANCE: i32 = 5;

#[must_use]
pub fn is_lit_campfire(block: &Block, state_id: BlockStateId) -> bool {
    block.has_tag(&tag::Block::MINECRAFT_CAMPFIRES)
        && CampfireLikeProperties::from_state_id(state_id).lit
}

#[must_use]
pub fn is_smokey_pos(world: &World, pos: &BlockPos) -> bool {
    let virtual_post = BoundingBox::new(
        Vector3::new(0.375, 0.0, 0.375),
        Vector3::new(0.625, 1.0, 0.625),
    );
    for dy in 1..=SMOKE_DISTANCE {
        let check_pos = BlockPos::new(pos.0.x, pos.0.y - dy, pos.0.z);
        let (block, state) = world.get_block_and_state(&check_pos);
        if is_lit_campfire(block, state.id) {
            return true;
        }
        // Intentionally pass the hive's `pos` for shape offset rather than `check_pos`.
        let smoke_blocked = state
            .get_block_collision_shapes_at(pos)
            .any(|shape| shape.intersects(&virtual_post));
        if smoke_blocked {
            let below_pos = check_pos.down();
            let (below_block, below_state_id) = world.get_block_and_state_id(&below_pos);
            return is_lit_campfire(below_block, below_state_id);
        }
    }
    false
}
