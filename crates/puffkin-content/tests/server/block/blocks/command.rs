use crate::test_support;
use puffkin_blocks::command::CommandBlock;
use puffkin_core::block::entities::command_block::CommandBlockEntity;
use puffkin_core::command::CommandSender;
use puffkin_core::world::World;
use puffkin_data::Block;
use puffkin_data::block_properties::{CommandBlockLikeProperties, Facing};
use puffkin_data::dimension::Dimension;
use puffkin_data::game_rules::{GameRule, GameRuleValue};
use puffkin_protocol::codec::var_int::VarInt;
use puffkin_protocol::java::server::play::SSetCommandBlock;
use puffkin_util::math::position::BlockPos;
use puffkin_util::text::TextComponent;
use puffkin_util::{GameMode, PermissionLvl};
use puffkin_world::chunk::ChunkData;
use puffkin_world::world::BlockFlags;
use std::sync::Arc;
use std::sync::atomic::Ordering;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn place(
    world: &Arc<World>,
    pos: BlockPos,
    block: &Block,
    facing: Facing,
) -> Result<Arc<CommandBlockEntity>, Box<dyn std::error::Error>> {
    let mut props = CommandBlockLikeProperties::default(block);
    props.facing = facing;
    world.set_block_state(&pos, props.to_state_id(block), BlockFlags::empty());
    puffkin_core::block::common::command_block::entity(world, &pos)
        .ok_or_else(|| "missing command block".into())
}

#[tokio::test]
async fn command_block_chain_turns_skips_inactive_and_stops_on_reentry() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let start = BlockPos::new(4, 64, 4);
    world
        .level
        .loaded_chunks
        .insert(start.chunk_position(), ChunkData::empty_sync(0, 0));
    let chain = &Block::CHAIN_COMMAND_BLOCK;
    let turn = place(&world, start, chain, Facing::East)?;
    turn.auto.store(false, Ordering::Relaxed);
    let middle = place(&world, BlockPos::new(5, 64, 4), chain, Facing::South)?;
    let end = place(&world, BlockPos::new(5, 64, 5), chain, Facing::North)?;
    end.set_command("sEaRgE");
    for limit in [0, 2, 3] {
        assert!(world.set_game_rule(
            &GameRule::MaxCommandSequenceLength,
            GameRuleValue::Int(limit)
        ));
        CommandBlock::chain_execute(&server, &world, start);
        assert_eq!(end.success_count.load(Ordering::Relaxed), 0);
        assert_eq!(middle.condition_met.load(Ordering::Relaxed), limit > 0);
    }
    middle
        .last_execution
        .store(CommandBlockEntity::NO_LAST_EXECUTION, Ordering::Relaxed);
    CommandBlock::chain_execute(&server, &world, start);
    assert_eq!(end.success_count.load(Ordering::Relaxed), 1);
    assert!(!turn.condition_met.load(Ordering::Relaxed));
    Ok(())
}

#[tokio::test]
async fn command_block_feedback_and_result_are_independent() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let pos = BlockPos::new(4, 64, 4);
    world
        .level
        .loaded_chunks
        .insert(pos.chunk_position(), ChunkData::empty_sync(0, 0));
    let entity = place(&world, pos, &Block::COMMAND_BLOCK, Facing::East)?;
    entity.update_last_execution.store(false, Ordering::Relaxed);
    let run = |command| CommandBlock::perform_command(&server, &world, &entity, command);
    assert!(world.set_game_rule(&GameRule::SendCommandFeedback, GameRuleValue::Bool(false)));
    let sender = CommandSender::command_block(entity.clone(), world.clone());
    assert!(world.set_game_rule(&GameRule::CommandBlockOutput, GameRuleValue::Bool(true)));
    assert!(sender.should_broadcast_console_to_ops());
    assert!(!sender.should_receive_feedback());
    assert!(world.set_game_rule(&GameRule::CommandBlockOutput, GameRuleValue::Bool(false)));
    assert!(!sender.should_broadcast_console_to_ops());
    sender.close_command_block_output();
    sender.send_message(TextComponent::text("late"));
    assert!(entity.get_last_output().is_none());
    assert!(run("/time query daytime"));
    assert_eq!(entity.success_count.load(Ordering::Relaxed), 1);
    assert!(entity.get_last_output().is_none());
    assert!(run("no_such_command"));
    assert_eq!(entity.success_count.load(Ordering::Relaxed), 0);
    assert!(entity.get_last_output().is_some());
    entity.track_output.store(false, Ordering::Relaxed);
    assert!(run("time query daytime"));
    assert_eq!(entity.success_count.load(Ordering::Relaxed), 1);
    assert!(entity.get_last_output().is_none());
    assert!(world.set_game_rule(&GameRule::CommandBlocksWork, GameRuleValue::Bool(false)));
    assert!(run("time query daytime"));
    assert_eq!(entity.success_count.load(Ordering::Relaxed), 0);
    Ok(())
}

#[tokio::test]
async fn command_block_concurrent_edits_keep_mode_and_command_together() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let pos = BlockPos::new(4, 64, 4);
    world
        .level
        .loaded_chunks
        .insert(pos.chunk_position(), ChunkData::empty_sync(0, 0));
    let entity = place(&world, pos, &Block::COMMAND_BLOCK, Facing::Up)?;
    let (first, _first_peer) = test_support::java_sound_recipient(&server, &world, "First")?;
    let (second, _second_peer) = test_support::java_sound_recipient(&server, &world, "Second")?;
    for player in [&first, &second] {
        player.gamemode.store(GameMode::Creative);
        player.permission_lvl.store(PermissionLvl::Two);
    }
    let impulse = first.client.java().ok_or("missing client")?;
    let repeating = second.client.java().ok_or("missing client")?;
    let manual = SSetCommandBlock {
        pos,
        command: "say impulse",
        mode: VarInt(2),
        flags: 0,
    };
    let automatic = SSetCommandBlock {
        pos,
        command: "say repeat",
        mode: VarInt(1),
        flags: SSetCommandBlock::FLAG_AUTOMATIC,
    };
    for _ in 0..64 {
        rayon::join(
            || impulse.handle_set_command_block(&first, &manual),
            || repeating.handle_set_command_block(&second, &automatic),
        );
        let repeats = world.get_block(&pos) == &Block::REPEATING_COMMAND_BLOCK;
        assert_eq!(
            entity.get_command(),
            if repeats {
                automatic.command
            } else {
                manual.command
            }
        );
        assert_eq!(entity.auto.load(Ordering::Relaxed), repeats);
    }
    Ok(())
}

#[tokio::test]
async fn command_block_editor_requires_permission_and_preserves_powered_entity() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let pos = BlockPos::new(4, 64, 4);
    world
        .level
        .loaded_chunks
        .insert(pos.chunk_position(), ChunkData::empty_sync(0, 0));
    let entity = place(&world, pos, &Block::COMMAND_BLOCK, Facing::Up)?;
    entity.powered.store(true, Ordering::Relaxed);
    entity.success_count.store(3, Ordering::Relaxed);
    entity.set_last_output(Some(TextComponent::text("old")));
    let (player, _peer) = test_support::java_sound_recipient(&server, &world, "Editor")?;
    let client = player.client.java().ok_or("missing client")?;
    let packet = SSetCommandBlock {
        pos,
        command: "/say hi",
        mode: VarInt(1),
        flags: SSetCommandBlock::FLAG_CONDITIONAL,
    };
    player.gamemode.store(GameMode::Creative);
    player.permission_lvl.store(PermissionLvl::Zero);
    client.handle_set_command_block(&player, &packet);
    assert_eq!(world.get_block(&pos), &Block::COMMAND_BLOCK);
    assert!(entity.get_command().is_empty());
    player.permission_lvl.store(PermissionLvl::Two);
    client.handle_set_command_block(&player, &packet);
    assert!(Arc::ptr_eq(
        &entity,
        &puffkin_core::block::common::command_block::entity(&world, &pos)
            .ok_or("missing entity")?
    ));
    assert_eq!(entity.get_command(), packet.command);
    assert_eq!(entity.success_count.load(Ordering::Relaxed), 0);
    assert!(entity.get_last_output().is_none());
    let props = CommandBlockLikeProperties::from_state_id(world.get_block_state_id(&pos));
    assert_eq!(props.facing, Facing::Up);
    assert!(props.conditional);
    assert!(world.is_block_tick_scheduled(&pos, &Block::REPEATING_COMMAND_BLOCK));
    Ok(())
}
