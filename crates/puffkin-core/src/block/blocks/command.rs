use std::sync::{Arc, atomic::Ordering};

use super::redstone::block_receives_redstone_power;
use crate::block::entities::{BlockEntity, command_block::CommandBlockEntity};
use crate::command::CommandSender;
use crate::command::context::command_source::{ResultValueTaker, ReturnValue, ReturnValueCallable};
use crate::command::errors::command_syntax_error::CommandSyntaxError;
use crate::entity::EntityBase;
use crate::{
    block::{
        BlockBehaviour, BlockMetadata, CanPlaceAtArgs, NormalUseArgs, OnNeighborUpdateArgs,
        OnPlaceArgs, OnScheduledTickArgs, registry::BlockActionResult,
    },
    server::Server,
    world::World,
};

use puffkin_data::block_properties::CommandBlockLikeProperties;
use puffkin_data::{Block, BlockId, BlockState, BlockStateId, FacingExt, Mirror, Rotation};

use puffkin_protocol::{codec::var_int::VarInt, java::client::play::CBlockEntityData};
use puffkin_util::{math::position::BlockPos, text::TextComponent};
use puffkin_world::tick::TickPriority;
use tracing::warn;

/// Counts the successes of the command that a command block runs.
struct SuccessCounter(Arc<CommandBlockEntity>);

impl ReturnValueCallable for SuccessCounter {
    fn call(&self, value: ReturnValue) -> Result<(), CommandSyntaxError> {
        if value.success_value() {
            self.0.success_count.fetch_add(1, Ordering::Relaxed);
        }
        Ok(())
    }
}

pub struct CommandBlock;

impl CommandBlock {
    fn conditions_met(world: &World, pos: &BlockPos) -> bool {
        let props = CommandBlockLikeProperties::from_state_id(world.get_block_state_id(pos));
        if !props.conditional {
            return true;
        }
        let behind = pos.offset(props.facing.opposite().to_block_direction().to_offset());
        matches!(
            world.get_block(&behind).id,
            BlockId::COMMAND_BLOCK
                | BlockId::CHAIN_COMMAND_BLOCK
                | BlockId::REPEATING_COMMAND_BLOCK
        ) && Self::entity(world, &behind)
            .is_some_and(|entity| entity.success_count.load(Ordering::Relaxed).cast_signed() > 0)
    }

    fn mark_condition_met(
        world: &World,
        command_block: &CommandBlockEntity,
        pos: &BlockPos,
    ) -> bool {
        let condition_met = Self::conditions_met(world, pos);
        if command_block
            .condition_met
            .swap(condition_met, Ordering::AcqRel)
            != condition_met
        {
            command_block.changes.mark_unsaved();
        }
        condition_met
    }

    pub(crate) fn schedule_auto_if_needed(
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
                block.id,
                BlockId::COMMAND_BLOCK | BlockId::REPEATING_COMMAND_BLOCK
            )
        {
            Self::schedule(world, block, entity);
        }
    }

    pub(crate) fn schedule(world: &World, block: &Block, entity: &CommandBlockEntity) {
        Self::mark_condition_met(world, entity, &entity.position);
        world.schedule_block_tick(block, entity.position, 1, TickPriority::Normal);
    }

    /// Mirrors vanilla CommandBlock.setPoweredAndUpdate: only a power edge mutates
    /// the powered state, and a REDSTONE-mode rising edge records the condition and
    /// schedules execution one tick later. Chain/automatic blocks do not schedule
    /// themselves from the edge.
    fn update(world: &World, block: &Block, command_block: &CommandBlockEntity, powered: bool) {
        let was_powered = command_block.powered.load(Ordering::Relaxed);
        if was_powered == powered {
            return;
        }

        command_block.powered.store(powered, Ordering::Relaxed);
        command_block.changes.mark_unsaved();
        if !powered
            || command_block.auto.load(Ordering::Relaxed)
            || block.id == Block::CHAIN_COMMAND_BLOCK.id
        {
            return;
        }

        Self::schedule(world, block, command_block);
    }

    pub fn perform_command(
        server: &Arc<Server>,
        world: &Arc<World>,
        entity: &Arc<CommandBlockEntity>,
        command: &str,
    ) -> bool {
        let now = world.get_world_age();
        if entity.last_execution.load(Ordering::Relaxed) == now {
            return false;
        }
        entity.changes.mark_unsaved();
        if command.eq_ignore_ascii_case("Searge") {
            entity.set_last_output(Some(TextComponent::text("#itzlipofutzli")));
            entity.success_count.store(1, Ordering::Relaxed);
            return true;
        }
        entity.success_count.store(0, Ordering::Relaxed);
        if world.level_info.load().game_rules.command_blocks_work && !command.is_empty() {
            entity.set_last_output(None);
            let source = CommandSender::command_block(entity.clone(), world.clone())
                .into_source(server)
                .with_command_result_taker(ResultValueTaker(vec![Arc::new(SuccessCounter(
                    entity.clone(),
                ))]));
            server
                .command_dispatcher
                .load()
                .handle_command(&source, command);
            source.output.close_command_block_output();
        }
        let last = if entity.update_last_execution.load(Ordering::Relaxed) {
            world.get_world_age()
        } else {
            CommandBlockEntity::NO_LAST_EXECUTION
        };
        entity.last_execution.store(last, Ordering::Relaxed);
        true
    }

    pub fn chain_execute(server: &Arc<Server>, world: &Arc<World>, start: BlockPos) {
        let limit = world
            .level_info
            .load()
            .game_rules
            .max_command_sequence_length
            .max(0);
        let mut remaining = limit;
        let mut pos = start;
        while remaining > 0 {
            remaining -= 1;
            let (block, state) = world.get_block_and_state_id(&pos);
            if block != &Block::CHAIN_COMMAND_BLOCK {
                break;
            }
            let Some(entity) = Self::entity(world, &pos) else {
                break;
            };
            let props = CommandBlockLikeProperties::from_state_id(state);
            if entity.powered.load(Ordering::Relaxed) || entity.auto.load(Ordering::Relaxed) {
                if Self::mark_condition_met(world, &entity, &pos) {
                    if !Self::perform_command(server, world, &entity, &entity.get_command()) {
                        break;
                    }
                    world.update_neighbour_for_output_signal(&pos, block);
                } else if props.conditional {
                    entity.reset_success();
                }
            }
            pos = pos.offset(props.facing.to_block_direction().to_offset());
        }
        if remaining == 0 {
            warn!("Command Block chain tried to execute more than {limit} steps!");
        }
    }

    pub fn entity(world: &World, pos: &BlockPos) -> Option<Arc<CommandBlockEntity>> {
        Arc::downcast::<CommandBlockEntity>(world.get_block_entity(pos)?).ok()
    }

    pub(crate) fn set_placed_by(
        world: &World,
        block: &Block,
        entity: &CommandBlockEntity,
        has_data: bool,
    ) {
        if has_data {
            Self::schedule_auto_if_needed(world, entity, &entity.position, false);
        } else {
            entity.track_output.store(
                world.level_info.load().game_rules.send_command_feedback,
                Ordering::Relaxed,
            );
            entity
                .auto
                .store(block == &Block::CHAIN_COMMAND_BLOCK, Ordering::Relaxed);
        }
        Self::update(
            world,
            block,
            entity,
            block_receives_redstone_power(world, &entity.position),
        );
    }
}

impl BlockMetadata for CommandBlock {
    fn ids() -> Box<[BlockId]> {
        [
            BlockId::COMMAND_BLOCK,
            BlockId::CHAIN_COMMAND_BLOCK,
            BlockId::REPEATING_COMMAND_BLOCK,
        ]
        .into()
    }
}

impl BlockBehaviour for CommandBlock {
    fn on_place(&self, args: OnPlaceArgs<'_>) -> BlockStateId {
        let mut props = CommandBlockLikeProperties::default(args.block);
        props.facing = args.player.get_entity().get_entity_facing_order()[0].opposite();
        props.to_state_id(args.block)
    }

    fn normal_use(&self, args: NormalUseArgs<'_>) -> BlockActionResult {
        if !args.player.can_use_game_master_blocks() {
            return BlockActionResult::Pass;
        }
        let Some(entity) = Self::entity(args.world, args.position) else {
            return BlockActionResult::Pass;
        };
        if let Some(client) = args.player.client.java() {
            let mut nbt = puffkin_nbt::NbtCompound::new();
            entity.write_nbt(&mut nbt);
            match puffkin_nbt::Nbt::from(nbt).try_write_unnamed() {
                Ok(bytes) => {
                    client.try_send_packet(&CBlockEntityData::new(
                        *args.position,
                        VarInt(entity.get_id() as i32),
                        bytes.as_ref().into(),
                    ));
                }
                Err(error) => {
                    tracing::error!(
                        "Failed to serialize command block NBT at {:?}: {error}",
                        args.position
                    );
                }
            }
        }
        BlockActionResult::SuccessServer
    }

    fn on_neighbor_update(&self, args: OnNeighborUpdateArgs<'_>) {
        if let Some(entity) = Self::entity(args.world, args.position) {
            Self::update(
                args.world,
                args.block,
                &entity,
                block_receives_redstone_power(args.world, args.position),
            );
        }
    }

    fn on_scheduled_tick(&self, args: OnScheduledTickArgs<'_>) {
        let world = args.world;
        let pos = args.position;
        let Some(entity) = Self::entity(world, pos) else {
            return;
        };
        let Some(server) = world.server.upgrade() else {
            return;
        };
        let (block, state) = world.get_block_and_state_id(pos);
        let props = CommandBlockLikeProperties::from_state_id(state);
        let repeating = block == &Block::REPEATING_COMMAND_BLOCK;
        if repeating || block == &Block::COMMAND_BLOCK {
            let was_met = entity.condition_met.load(Ordering::Acquire);
            if repeating {
                Self::mark_condition_met(world, &entity, pos);
            }
            if was_met {
                let command = entity.get_command();
                if command.is_empty() {
                    entity.reset_success();
                } else {
                    Self::perform_command(&server, world, &entity, &command);
                }
                Self::chain_execute(
                    &server,
                    world,
                    pos.offset(props.facing.to_block_direction().to_offset()),
                );
            } else if props.conditional {
                entity.reset_success();
            }
            if repeating
                && (entity.powered.load(Ordering::Relaxed) || entity.auto.load(Ordering::Relaxed))
            {
                world.schedule_block_tick(block, *pos, 1, TickPriority::Normal);
            }
        }
        world.update_neighbour_for_output_signal(pos, block);
    }

    fn can_place_at(&self, args: CanPlaceAtArgs<'_>) -> bool {
        args.player
            .is_none_or(crate::entity::player::Player::can_use_game_master_blocks)
    }

    fn get_comparator_output(&self, args: crate::block::GetComparatorOutputArgs<'_>) -> Option<u8> {
        let entity = Self::entity(args.world, args.position)?;
        Some(
            entity
                .success_count
                .load(Ordering::Acquire)
                .cast_signed()
                .clamp(0, i32::from(u8::MAX)) as u8,
        )
    }

    fn mirror(&self, block: &Block, state: BlockStateId, mirror: Mirror) -> &'static BlockState {
        let facing = CommandBlockLikeProperties::from_state_id(state)
            .facing
            .to_block_direction();
        self.rotate(block, state, mirror.get_rotation_for_direction(facing))
    }

    fn rotate(
        &self,
        block: &Block,
        state_id: BlockStateId,
        rotation: Rotation,
    ) -> &'static BlockState {
        let mut props = CommandBlockLikeProperties::from_state_id(state_id);
        props.facing = rotation
            .rotate(props.facing.to_block_direction())
            .to_facing();
        BlockState::from_id(props.to_state_id(block))
    }
}
