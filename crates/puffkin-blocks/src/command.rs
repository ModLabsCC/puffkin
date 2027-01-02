use puffkin_core::block::common::command_block;
use std::sync::{Arc, atomic::Ordering};

use puffkin_core::block::common::redstone::block_receives_redstone_power;
use puffkin_core::block::entities::{BlockEntity, command_block::CommandBlockEntity};
use puffkin_core::command::CommandSender;
use puffkin_core::command::context::command_source::{
    ResultValueTaker, ReturnValue, ReturnValueCallable,
};
use puffkin_core::command::errors::command_syntax_error::CommandSyntaxError;
use puffkin_core::entity::EntityBase;
use puffkin_core::{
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
            if !block.works_like(&Block::CHAIN_COMMAND_BLOCK) {
                break;
            }
            let Some(entity) = command_block::entity(world, &pos) else {
                break;
            };
            let props = CommandBlockLikeProperties::from_state_id(state);
            if entity.powered.load(Ordering::Relaxed) || entity.auto.load(Ordering::Relaxed) {
                if command_block::mark_condition_met(world, &entity, &pos) {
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
        let Some(entity) = command_block::entity(args.world, args.position) else {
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
        if let Some(entity) = command_block::entity(args.world, args.position) {
            command_block::update(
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
        let Some(entity) = command_block::entity(world, pos) else {
            return;
        };
        let Some(server) = world.server.upgrade() else {
            return;
        };
        let (block, state) = world.get_block_and_state_id(pos);
        let props = CommandBlockLikeProperties::from_state_id(state);
        let repeating = block.works_like(&Block::REPEATING_COMMAND_BLOCK);
        if repeating || block.works_like(&Block::COMMAND_BLOCK) {
            let was_met = entity.condition_met.load(Ordering::Acquire);
            if repeating {
                command_block::mark_condition_met(world, &entity, pos);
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
            .is_none_or(puffkin_core::entity::player::Player::can_use_game_master_blocks)
    }

    fn get_comparator_output(
        &self,
        args: puffkin_core::block::GetComparatorOutputArgs<'_>,
    ) -> Option<u8> {
        let entity = command_block::entity(args.world, args.position)?;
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
