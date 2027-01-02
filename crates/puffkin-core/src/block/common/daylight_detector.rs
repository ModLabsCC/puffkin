//! Daylight detector rules that the block entity shares with the block.

use crate::world::World;
use puffkin_data::Block;
use puffkin_util::math::{cos, position::BlockPos};
use puffkin_world::world::BlockFlags;
use std::sync::Arc;

pub type DaylightDetectorProperties =
    puffkin_data::block_properties::DaylightDetectorLikeProperties;

#[must_use]
pub fn calculate_signal_strength(
    effective_sky_brightness: i32,
    sun_angle_radians: f32,
    is_inverted: bool,
) -> u8 {
    let mut target = effective_sky_brightness;
    let mut sun_angle = sun_angle_radians;
    if is_inverted {
        target = 15 - target;
    } else if target > 0 {
        let offset = if sun_angle < std::f32::consts::PI {
            0.0
        } else {
            std::f32::consts::PI * 2.0
        };
        sun_angle += (offset - sun_angle) * 0.2;
        target = ((target as f32 * cos(sun_angle)) + 0.5).floor() as i32;
    }

    target.clamp(0, 15) as u8
}

pub fn update_signal_strength(world: &Arc<World>, block_pos: &BlockPos) {
    let (block, state) = world.get_block_and_state(block_pos);
    // A converted world can keep the block entity after its block is gone.
    if !block.works_like(&Block::DAYLIGHT_DETECTOR) {
        return;
    }
    let mut props = DaylightDetectorProperties::from_state_id(state.id);

    let target = calculate_signal_strength(
        world.get_effective_sky_brightness(block_pos),
        world.get_sun_angle(block_pos),
        props.inverted,
    );

    if props.power != target {
        props.power = target;
        let new_state = props.to_state_id(block);
        world.set_block_state(block_pos, new_state, BlockFlags::NOTIFY_ALL);
    }
}
