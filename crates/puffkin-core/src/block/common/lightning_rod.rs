//! Lightning rod rules that lightning bolts share with the block.

use crate::world::World;
use puffkin_data::FacingExt;
use puffkin_data::block_properties::LightningRodLikeProperties;
use puffkin_data::world::WorldEvent;
use puffkin_util::math::position::BlockPos;
use puffkin_world::tick::TickPriority;
use puffkin_world::world::BlockFlags;
use std::sync::Arc;

pub fn trigger(world: &Arc<World>, pos: &BlockPos) {
    let (block, state_id) = world.get_block_and_state_id(pos);
    let mut props = LightningRodLikeProperties::from_state_id(state_id);
    if !props.powered {
        props.powered = true;
        world.set_block_state(pos, props.to_state_id(block), BlockFlags::NOTIFY_ALL);

        update_neighbors(world, pos, props);

        // In vanilla, it stays powered for 8 ticks (4 redstone ticks) before scheduled tick turns it off.
        world.schedule_block_tick(block, *pos, 8, TickPriority::Normal);

        let axis_data = match props.facing.to_block_direction().to_axis() {
            puffkin_data::block_properties::Axis::X => 0,
            puffkin_data::block_properties::Axis::Y => 1,
            puffkin_data::block_properties::Axis::Z => 2,
        };
        world.sync_world_event(WorldEvent::ParticlesElectricSpark, *pos, axis_data);
    }
}

pub fn update_neighbors(world: &Arc<World>, pos: &BlockPos, props: LightningRodLikeProperties) {
    // The block it is attached to is in the opposite of the facing direction
    let attached_pos = pos.offset(props.facing.opposite().to_block_direction().to_offset());
    world.update_neighbors(&attached_pos, None);
}
