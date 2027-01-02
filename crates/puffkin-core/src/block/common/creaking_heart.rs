//! Creaking heart rules that the world and the block entity share with the block.

use crate::block::entities::{BlockEntity, creaking_heart::CreakingHeartBlockEntity};
use crate::entity::{experience_orb::ExperienceOrbEntity, player::Player};
use crate::world::World;
use puffkin_data::block_properties::{
    Axis, CreakingHeartLikeProperties, CreakingHeartState, PaleOakWoodLikeProperties,
};
use puffkin_data::damage::DamageType;
use puffkin_data::tag::{self, Taggable};
use puffkin_data::{Block, BlockStateId};
use puffkin_util::{gamemode::GameMode, math::position::BlockPos};
use puffkin_world::tick::TickPriority;
use std::sync::Arc;

pub fn active_state(world: &World, pos: &BlockPos) -> CreakingHeartState {
    if world.creaking_active(pos) {
        CreakingHeartState::Awake
    } else {
        CreakingHeartState::Dormant
    }
}

#[must_use]
pub fn is_aligned_pale_oak_log(state_id: BlockStateId, axis: Axis) -> bool {
    state_id
        .to_block()
        .has_tag(&tag::Block::MINECRAFT_PALE_OAK_LOGS)
        && PaleOakWoodLikeProperties::from_state_id(state_id).axis == axis
}

pub fn has_required_logs(world: &World, pos: &BlockPos, axis: Axis) -> Option<bool> {
    let (first, second) = match axis {
        Axis::X => (pos.west(), pos.east()),
        Axis::Y => (pos.down(), pos.up()),
        Axis::Z => (pos.north(), pos.south()),
    };
    let aligned = |position: &BlockPos| match world.get_block_state_id_if_loaded(position) {
        Some(state) => Some(is_aligned_pale_oak_log(state, axis)),
        None if world.is_in_build_limit(*position) => None,
        None => Some(false),
    };
    match (aligned(&first), aligned(&second)) {
        (Some(false), _) | (_, Some(false)) => Some(false),
        (Some(true), Some(true)) => Some(true),
        _ => None,
    }
}

pub fn restore_support_check(world: &World, pos: BlockPos) {
    let Some(state) = world.get_block_state_id_if_loaded(&pos) else {
        return;
    };
    if !state.to_block().works_like(&Block::CREAKING_HEART) {
        return;
    }
    let props = CreakingHeartLikeProperties::from_state_id(state);
    if props.creaking_heart_state == CreakingHeartState::Uprooted
        && has_required_logs(world, &pos, props.axis) != Some(false)
    {
        world.level.schedule_persistent_block_tick(
            &Block::CREAKING_HEART,
            pos,
            1,
            TickPriority::Normal,
        );
    }
}

pub fn player_will_destroy(
    world: &Arc<World>,
    pos: &BlockPos,
    entity: &dyn BlockEntity,
    player: &Player,
    experience: u32,
) {
    if let Some(heart) = entity.as_any().downcast_ref::<CreakingHeartBlockEntity>()
        && heart.destroy_protector(
            world,
            Some(DamageType::PLAYER_ATTACK),
            Some(player),
            Some(player),
        )
        && experience > 0
    {
        ExperienceOrbEntity::spawn(world, pos.to_centered_f64(), experience);
    }
}

pub fn break_experience(world: &World, state: BlockStateId, player: &Player) -> u32 {
    if !matches!(
        player.gamemode.load(),
        GameMode::Creative | GameMode::Spectator
    ) && CreakingHeartLikeProperties::from_state_id(state).natural
    {
        let experience = world.random().next_inbetween_i32(20, 24) as u32;
        if world.level_info.load().game_rules.block_drops {
            experience
        } else {
            0
        }
    } else {
        0
    }
}
