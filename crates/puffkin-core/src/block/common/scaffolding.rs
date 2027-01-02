//! Scaffolding rules that the world and the item share with the block.

use crate::entity::EntityBase;
use puffkin_data::BlockState;
use puffkin_data::block_properties::ScaffoldingLikeProperties;
use puffkin_data::{Block, BlockDirection};
use puffkin_util::math::boundingbox::BoundingBox;
use puffkin_util::math::position::BlockPos;
use puffkin_world::world::BlockAccessor;

pub const STABILITY_MAX_DISTANCE: u8 = 7;

pub const SHAPE_UNSTABLE_BOTTOM: BoundingBox =
    BoundingBox::new_array([0.0, 0.0, 0.0], [1.0, 0.125, 1.0]);

/// Vanilla `Shapes.block().move(0.0, -1.0, 0.0)`.
pub const SHAPE_BELOW_BLOCK: BoundingBox =
    BoundingBox::new_array([0.0, -1.0, 0.0], [1.0, 0.0, 1.0]);

/// Vanilla `ScaffoldingBlock.getCollisionShape` for an entity.
///
/// Solid from above unless it is descending, otherwise only the bottom plate of a hanging bottom block. The extracted
/// collision shape is `SHAPE_STABLE`.
pub fn collision_shapes_for_entity<'a>(
    entity: &dyn EntityBase,
    state: &'a BlockState,
    position: &'a BlockPos,
) -> impl Iterator<Item = BoundingBox> + 'a {
    let entity = entity.get_entity();
    let stable =
        entity.is_above_shape(&BoundingBox::full_block(), position) && !entity.is_descending();
    let props = ScaffoldingLikeProperties::from_state_id(state.id);
    let unstable_bottom = !stable
        && props.distance != 0
        && props.bottom
        && entity.is_above_shape(&SHAPE_BELOW_BLOCK, position);
    state
        .get_block_collision_shapes_at(position)
        .filter(move |_| stable)
        .chain(unstable_bottom.then_some(SHAPE_UNSTABLE_BOTTOM))
}

#[must_use]
pub fn get_distance(world: &dyn BlockAccessor, pos: &BlockPos) -> u8 {
    let below_pos = pos.down();
    let (below_block, below_state) = world.get_block_and_state(&below_pos);
    let mut min_dist = 7u8;
    if below_block.works_like(&Block::SCAFFOLDING) {
        min_dist = ScaffoldingLikeProperties::from_state_id(below_state.id).distance;
    } else if below_state.is_side_solid(BlockDirection::Up) {
        return 0;
    }

    for dir in BlockDirection::horizontal() {
        let neighbor_pos = pos.offset(dir.to_offset());
        let (neighbor_block, neighbor_state) = world.get_block_and_state(&neighbor_pos);
        if neighbor_block.works_like(&Block::SCAFFOLDING) {
            let dist = ScaffoldingLikeProperties::from_state_id(neighbor_state.id).distance;
            min_dist = min_dist.min(dist.saturating_add(1));
            if min_dist == 1 {
                break;
            }
        }
    }
    min_dist.min(7)
}
