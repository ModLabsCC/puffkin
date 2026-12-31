use std::sync::Arc;

use puffkin_core::plugin::api::events::block::{
    block_grow::BlockGrowEvent, block_spread::BlockSpreadEvent,
};
use puffkin_core::world::World;
use puffkin_data::BlockStateId;
use puffkin_util::math::position::BlockPos;

/// Asks plugins whether the plant at `plant` may grow by putting `new_state_id` at `pos`.
///
/// Both are the same place for one that only gets older. Returns the state to put there, or `None`
/// if everything has to stay as it is.
#[must_use]
pub fn may_grow(
    world: &Arc<World>,
    plant: &BlockPos,
    pos: &BlockPos,
    new_state_id: BlockStateId,
) -> Option<BlockStateId> {
    if !world.is_observed::<BlockGrowEvent>() {
        return Some(new_state_id);
    }
    let plant_state_id = world.get_block_state_id(plant);
    let (old_block, old_state_id) = world.get_block_and_state_id(pos);
    let event = BlockGrowEvent::new(
        world.clone(),
        old_block,
        old_state_id,
        new_state_id.to_block(),
        new_state_id,
        *pos,
    );
    let event = world.fire_block_event(pos, old_block, event)?;
    (world.get_block_state_id(plant) == plant_state_id).then_some(event.new_state_id)
}

/// Like [`may_grow`], for the block at `source` that puts `new_state_id` at another place.
#[must_use]
pub fn may_spread(
    world: &Arc<World>,
    source: &BlockPos,
    target: &BlockPos,
    new_state_id: BlockStateId,
) -> Option<BlockStateId> {
    if !world.is_observed::<BlockSpreadEvent>() {
        return Some(new_state_id);
    }
    let source_state_id = world.get_block_state_id(source);
    let event = BlockSpreadEvent::new(*source, *target, world.clone(), new_state_id);
    let event = world.fire_block_event(target, world.get_block(target), event)?;
    (world.get_block_state_id(source) == source_state_id).then_some(event.new_state_id)
}
