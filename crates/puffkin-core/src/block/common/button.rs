//! Button rules that tests share with the block.

use crate::block::common::lever::LeverLikePropertiesExt;
use crate::entity::EntityBase;
use crate::world::World;
use crate::world::game_event::GameEventContext;
use puffkin_data::Block;
use puffkin_data::game_event::GameEvent;
use puffkin_data::sound::{Sound, SoundCategory};
use puffkin_data::{tag, tag::Taggable};
use puffkin_util::math::position::BlockPos;
use puffkin_world::tick::TickPriority;
use puffkin_world::world::BlockFlags;
use std::sync::Arc;

pub type ButtonLikeProperties = puffkin_data::block_properties::LeverLikeProperties;

#[must_use]
pub fn is_stone_button(block: &Block) -> bool {
    block.works_like(&Block::STONE_BUTTON) || block.works_like(&Block::POLISHED_BLACKSTONE_BUTTON)
}

#[must_use]
pub fn get_sound(block: &Block, on: bool) -> Option<Sound> {
    block.block_set_type.map(|set_type| {
        if on {
            set_type.button_click_on
        } else {
            set_type.button_click_off
        }
    })
}

/// Presses the button, unless it is already pressed.
///
/// Returns whether it was pressed, so callers can tell the two cases apart the way vanilla's
/// `ButtonBlock::useWithoutItem` does. The client of a pressing `player` plays the
/// click itself.
pub fn press(world: &Arc<World>, block_pos: &BlockPos, source: Option<&dyn EntityBase>) -> bool {
    let (block, state) = world.get_block_and_state_id(block_pos);
    if !block.has_tag(&tag::Block::MINECRAFT_BUTTONS) {
        return false;
    }

    let mut button_props = ButtonLikeProperties::from_state_id(state);
    if button_props.powered {
        return false;
    }

    button_props.powered = true;
    if world
        .set_block_state_if(
            block_pos,
            button_props.to_state_id(block),
            BlockFlags::NOTIFY_ALL,
            |current| current == state,
        )
        .is_none()
    {
        return false;
    }
    update_neighbors(world, block_pos, button_props);
    let delay = if is_stone_button(block) { 20 } else { 30 };
    world.schedule_block_tick(block, *block_pos, delay, TickPriority::Normal);
    if let Some(sound) = get_sound(block, true) {
        if let Some(player) = source.and_then(EntityBase::get_player) {
            world.play_block_sound_expect(player, sound, SoundCategory::Blocks, *block_pos);
        } else {
            world.play_block_sound(sound, SoundCategory::Blocks, *block_pos);
        }
    }
    world.emit_game_event_with_context(
        GameEvent::BlockActivate.name(),
        block_pos.to_centered_f64(),
        &GameEventContext::new(source, None),
    );

    true
}

pub fn update_neighbors(world: &Arc<World>, block_pos: &BlockPos, props: ButtonLikeProperties) {
    let direction = props.get_direction().opposite();
    world.update_neighbors(block_pos, None);
    world.update_neighbors(&block_pos.offset(direction.to_offset()), None);
}
