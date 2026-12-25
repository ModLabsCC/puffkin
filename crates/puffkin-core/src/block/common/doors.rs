//! Door rules that mobs share with the block.

use crate::world::World;
use puffkin_data::BlockDirection;
use puffkin_data::BlockStateId;
use puffkin_data::block_properties::DoubleBlockHalf;
use puffkin_data::sound::Sound;
use puffkin_data::tag::Taggable;
use puffkin_data::{Block, tag};
use puffkin_util::math::position::BlockPos;
use puffkin_world::world::BlockFlags;
use std::sync::Arc;

pub type DoorProperties = puffkin_data::block_properties::OakDoorLikeProperties;

#[must_use]
pub fn get_sound(block: &Block, open: bool) -> Option<Sound> {
    block.block_set_type.map(|set_type| {
        if open {
            set_type.door_open
        } else {
            set_type.door_close
        }
    })
}

pub fn set_open(world: &Arc<World>, block_pos: &BlockPos, open: bool) {
    let (block, block_state) = world.get_block_and_state_id(block_pos);
    if !block.has_tag(&tag::Block::MINECRAFT_DOORS) {
        return;
    }
    set_open_in_state(world, block_pos, block, block_state, open);
}

pub fn set_open_in_state(
    world: &Arc<World>,
    block_pos: &BlockPos,
    block: &Block,
    block_state: BlockStateId,
    open: bool,
) {
    let mut door_props = DoorProperties::from_state_id(block_state);
    if door_props.open == open {
        return;
    }
    door_props.open = open;

    let other_half = match door_props.half {
        DoubleBlockHalf::Upper => BlockDirection::Down,
        DoubleBlockHalf::Lower => BlockDirection::Up,
    };
    let other_pos = block_pos.offset(other_half.to_offset());

    let (other_block, other_state_id) = world.get_block_and_state_id(&other_pos);

    let flags = BlockFlags::NOTIFY_LISTENERS | BlockFlags::SKIP_DROPS;
    if world
        .set_block_state_if(block_pos, door_props.to_state_id(block), flags, |state| {
            state == block_state
        })
        .is_none()
    {
        return;
    }

    if other_block.id == block.id {
        let mut other_door_props = DoorProperties::from_state_id(other_state_id);
        other_door_props.open = open;
        world.set_block_state_if(
            &other_pos,
            other_door_props.to_state_id(other_block),
            flags,
            |state| state == other_state_id,
        );
    }

    if let Some(sound) = get_sound(block, open) {
        world.play_block_toggle_sound(sound, *block_pos);
    }
    let game_event = if open {
        puffkin_data::game_event::GameEvent::BlockOpen
    } else {
        puffkin_data::game_event::GameEvent::BlockClose
    };
    world.emit_game_event(game_event.name(), block_pos.to_centered_f64());
}

#[must_use]
pub fn is_wooden_door(world: &World, block_pos: &BlockPos) -> bool {
    let block = world.get_block(block_pos);
    block.has_tag(&tag::Block::MINECRAFT_WOODEN_DOORS)
}

#[must_use]
pub fn is_open(world: &World, block_pos: &BlockPos) -> bool {
    let (block, block_state) = world.get_block_and_state_id(block_pos);
    if !block.has_tag(&tag::Block::MINECRAFT_DOORS) {
        return false;
    }
    let door_props = DoorProperties::from_state_id(block_state);
    door_props.open
}
