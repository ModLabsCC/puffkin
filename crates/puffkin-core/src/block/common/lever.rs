//! Lever rules that tests share with the block.

use crate::world::World;
use puffkin_data::{
    Block, BlockDirection, HorizontalFacingExt,
    block_properties::{AttachFace, LeverLikeProperties},
    game_event::GameEvent,
    sound::{Sound, SoundCategory},
};
use puffkin_util::math::position::BlockPos;
use puffkin_world::world::BlockFlags;
use std::sync::Arc;

pub fn play_lever_sound(world: &Arc<World>, block_pos: &BlockPos, powered: bool) {
    world.play_sound_fine(
        Sound::BlockLeverClick,
        SoundCategory::Blocks,
        &block_pos.to_centered_f64(),
        0.3,
        if powered { 0.6 } else { 0.5 },
    );
}

pub fn pull(world: &Arc<World>, block_pos: &BlockPos) {
    let (block, state) = world.get_block_and_state_id(block_pos);
    if !block.works_like(&Block::LEVER) {
        return;
    }

    let mut lever_props = LeverLikeProperties::from_state_id(state);
    lever_props.powered = !lever_props.powered;
    if world
        .set_block_state_if(
            block_pos,
            lever_props.to_state_id(block),
            BlockFlags::NOTIFY_ALL,
            |current| current == state,
        )
        .is_none()
    {
        return;
    }

    update_neighbors(world, block_pos, lever_props);

    play_lever_sound(world, block_pos, lever_props.powered);

    let game_event = if lever_props.powered {
        GameEvent::BlockActivate
    } else {
        GameEvent::BlockDeactivate
    };
    world.emit_game_event(game_event.name(), block_pos.to_centered_f64());
}

pub fn update_neighbors(
    world: &Arc<World>,
    block_pos: &BlockPos,
    lever_props: LeverLikeProperties,
) {
    let direction = lever_props.get_direction().opposite();
    world.update_neighbors(block_pos, None);
    world.update_neighbors(&block_pos.offset(direction.to_offset()), None);
}

pub trait LeverLikePropertiesExt {
    fn get_direction(&self) -> BlockDirection;
}

impl LeverLikePropertiesExt for LeverLikeProperties {
    fn get_direction(&self) -> BlockDirection {
        match self.face {
            AttachFace::Ceiling => BlockDirection::Down,
            AttachFace::Floor => BlockDirection::Up,
            AttachFace::Wall => self.facing.to_block_direction(),
        }
    }
}
