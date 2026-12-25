use puffkin_core::block::common::redstone;
use puffkin_data::{
    Block, BlockDirection, BlockState, block_properties::RedstoneWireLikeProperties,
};
use puffkin_util::math::position::BlockPos;

use puffkin_core::world::World;

pub mod bell;
pub mod buttons;
pub mod comparator;
pub mod copper_bulb;
pub mod crafter;
pub mod daylight_detector;
pub mod dropper;
pub mod lever;
pub mod lightning_rod;
pub mod observer;
pub mod pressure_plate;
pub mod rails;
pub mod redstone_block;
pub mod redstone_lamp;
pub mod redstone_ore;
pub mod redstone_torch;
pub mod redstone_wire;
pub mod repeater;
pub mod sculk_sensor;
pub mod target_block;
pub mod tripwire;
pub mod tripwire_hook;

// abstract
pub mod abstract_redstone_gate;
pub mod dispenser;

pub fn get_redstone_power_no_dust(
    block: &Block,
    state: &BlockState,
    world: &World,
    pos: BlockPos,
    facing: BlockDirection,
) -> u8 {
    if state.is_solid_block() {
        return std::cmp::max(
            redstone::get_max_strong_power(world, &pos, false),
            redstone::get_weak_power(block, state, world, &pos, facing, false),
        );
    }
    redstone::get_weak_power(block, state, world, &pos, facing, false)
}

pub fn get_max_weak_power(world: &World, pos: &BlockPos, dust_power: bool) -> u8 {
    let mut max_power = 0;
    for side in BlockDirection::all() {
        let (block, state) = world.get_block_and_state(&pos.offset(side.to_offset()));
        max_power = max_power.max(redstone::get_weak_power(
            block,
            state,
            world,
            &pos.offset(side.to_offset()),
            side,
            dust_power,
        ));
    }
    max_power
}

pub fn diode_get_input_strength(world: &World, pos: &BlockPos, facing: BlockDirection) -> u8 {
    let input_pos = pos.offset(facing.to_offset());
    let (input_block, input_state) = world.get_block_and_state(&input_pos);
    let power: u8 =
        redstone::get_redstone_power(input_block, input_state, world, &input_pos, facing);
    if power >= 15 {
        return power;
    }
    power.max(if input_block == &Block::REDSTONE_WIRE {
        RedstoneWireLikeProperties::from_state_id(input_state.id).power
    } else {
        0
    })
}

/// Fires `BlockRedstoneEvent` when a redstone-driven block changes powered state.
/// Returns `None` if cancelled by a plugin, or `Some(new_powered)` otherwise.
pub(crate) fn fire_block_redstone_event(
    world: &std::sync::Arc<World>,
    pos: BlockPos,
    state_id: puffkin_data::BlockStateId,
    was_powered: bool,
    is_powered: bool,
) -> Option<bool> {
    let Some(server) = world.server.upgrade() else {
        return Some(is_powered);
    };
    let old_current = if was_powered { 15 } else { 0 };
    let new_current = if is_powered { 15 } else { 0 };
    let event = server.plugin_manager.fire_blocking(
        &server,
        puffkin_core::plugin::api::events::block::block_redstone::BlockRedstoneEvent::new(
            world.clone(),
            state_id,
            pos,
            old_current,
            new_current,
        ),
    );
    if event.cancelled {
        None
    } else {
        Some(event.new_current > 0)
    }
}
