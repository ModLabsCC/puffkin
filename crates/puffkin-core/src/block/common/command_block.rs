//! Command block rules that placement and packets share with the block.

use crate::block::common::redstone::block_receives_redstone_power;
use crate::block::entities::command_block::CommandBlockEntity;
use crate::world::World;
use puffkin_data::block_properties::CommandBlockLikeProperties;
use puffkin_data::{Block, BlockId, FacingExt};
use puffkin_util::math::position::BlockPos;
use puffkin_world::tick::TickPriority;
use std::sync::{Arc, atomic::Ordering};

pub fn conditions_met(world: &World, pos: &BlockPos) -> bool {
    let props = CommandBlockLikeProperties::from_state_id(world.get_block_state_id(pos));
    if !props.conditional {
        return true;
    }
    let behind = pos.offset(props.facing.opposite().to_block_direction().to_offset());
    matches!(
        world.get_block(&behind).id,
        BlockId::COMMAND_BLOCK | BlockId::CHAIN_COMMAND_BLOCK | BlockId::REPEATING_COMMAND_BLOCK
    ) && entity(world, &behind)
        .is_some_and(|entity| entity.success_count.load(Ordering::Relaxed).cast_signed() > 0)
}

pub fn mark_condition_met(
    world: &World,
    command_block: &CommandBlockEntity,
    pos: &BlockPos,
) -> bool {
    let condition_met = conditions_met(world, pos);
    if command_block
        .condition_met
        .swap(condition_met, Ordering::AcqRel)
        != condition_met
    {
        command_block.changes.mark_unsaved();
    }
    condition_met
}

pub fn schedule_auto_if_needed(
    world: &World,
    entity: &CommandBlockEntity,
    pos: &BlockPos,
    previous_auto: bool,
) {
    let block = world.get_block(pos);
    if !previous_auto
        && entity.auto.load(Ordering::Relaxed)
        && !entity.powered.load(Ordering::Relaxed)
        && matches!(
            block.base_id(),
            BlockId::COMMAND_BLOCK | BlockId::REPEATING_COMMAND_BLOCK
        )
    {
        schedule(world, block, entity);
    }
}

pub fn schedule(world: &World, block: &Block, entity: &CommandBlockEntity) {
    mark_condition_met(world, entity, &entity.position);
    world.schedule_block_tick(block, entity.position, 1, TickPriority::Normal);
}

/// Mirrors vanilla `CommandBlock.setPoweredAndUpdate`.
///
/// Only a power edge mutates the powered state, and a REDSTONE-mode rising edge records the condition and
/// schedules execution one tick later. Chain/automatic blocks do not schedule
/// themselves from the edge.
pub fn update(world: &World, block: &Block, command_block: &CommandBlockEntity, powered: bool) {
    let was_powered = command_block.powered.load(Ordering::Relaxed);
    if was_powered == powered {
        return;
    }

    command_block.powered.store(powered, Ordering::Relaxed);
    command_block.changes.mark_unsaved();
    if !powered
        || command_block.auto.load(Ordering::Relaxed)
        || block.works_like(&Block::CHAIN_COMMAND_BLOCK)
    {
        return;
    }

    schedule(world, block, command_block);
}

pub fn entity(world: &World, pos: &BlockPos) -> Option<Arc<CommandBlockEntity>> {
    Arc::downcast::<CommandBlockEntity>(world.get_block_entity(pos)?).ok()
}

pub fn set_placed_by(world: &World, block: &Block, entity: &CommandBlockEntity, has_data: bool) {
    if has_data {
        schedule_auto_if_needed(world, entity, &entity.position, false);
    } else {
        entity.track_output.store(
            world.level_info.load().game_rules.send_command_feedback,
            Ordering::Relaxed,
        );
        entity.auto.store(
            block.works_like(&Block::CHAIN_COMMAND_BLOCK),
            Ordering::Relaxed,
        );
    }
    update(
        world,
        block,
        entity,
        block_receives_redstone_power(world, &entity.position),
    );
}
