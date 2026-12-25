use std::sync::Arc;

use puffkin_data::{
    Block,
    block_properties::{HorizontalFacing, TripwireHookLikeProperties, TripwireLikeProperties},
    entity::EntityType,
    item::Item,
    item_stack::ItemStack,
};
use puffkin_gametest::{GameTestContext, GameTestResult};
use puffkin_util::{
    GameMode, Hand, PermissionLvl,
    math::{position::BlockPos, vector3::Vector3},
};

use super::redstone_computers::rotated;
use puffkin_core::{
    entity::{Entity, decoration::armor_stand::ArmorStandEntity},
    server::server_test_manager::server_world,
};

const WEST_HOOK: BlockPos = BlockPos::new(1, 1, 2);
const WIRE: BlockPos = BlockPos::new(2, 1, 2);
const EAST_HOOK: BlockPos = BlockPos::new(3, 1, 2);

async fn build_tripwire(test: &GameTestContext) -> GameTestResult<()> {
    test.set_dimensions(5, 4, 5).await?;
    test.build_floor(5, 5, &Block::STONE).await?;

    let west_wall = BlockPos::new(0, 1, 2);
    let east_wall = BlockPos::new(4, 1, 2);

    test.set_block_default(&west_wall, &Block::STONE).await?;
    test.set_block_default(&east_wall, &Block::STONE).await?;

    let mut west_hook_props = TripwireHookLikeProperties::default(&Block::TRIPWIRE_HOOK);
    west_hook_props.facing = HorizontalFacing::East;
    let west_hook = west_hook_props.to_state_id(&Block::TRIPWIRE_HOOK);
    test.set_block(&WEST_HOOK, rotated(test, west_hook).await?)
        .await?;

    let mut east_hook_props = TripwireHookLikeProperties::default(&Block::TRIPWIRE_HOOK);
    east_hook_props.facing = HorizontalFacing::West;
    let east_hook = east_hook_props.to_state_id(&Block::TRIPWIRE_HOOK);
    test.set_block(&EAST_HOOK, rotated(test, east_hook).await?)
        .await?;

    let mut wire_props = TripwireLikeProperties::default(&Block::TRIPWIRE);
    wire_props.east = true;
    wire_props.west = true;
    let wire = wire_props.to_state_id(&Block::TRIPWIRE);
    test.set_block(&WIRE, rotated(test, wire).await?).await
}

async fn hook(
    test: &GameTestContext,
    position: &BlockPos,
) -> GameTestResult<TripwireHookLikeProperties> {
    test.assert_block_present(position, &Block::TRIPWIRE_HOOK)
        .await?;
    Ok(TripwireHookLikeProperties::from_state_id(
        test.block_state_id(position).await,
    ))
}

pub(super) async fn test_tripwire_entity_collision(test: GameTestContext) -> GameTestResult<()> {
    build_tripwire(&test).await?;
    test.spawn_entity("minecraft:armor_stand", Vector3::new(2.5, 1.0, 2.5))
        .await?;

    test.succeed_when(move |test| async move {
        let wire_state = TripwireLikeProperties::from_state_id(test.block_state_id(&WIRE).await);
        let west_state = hook(&test, &WEST_HOOK).await?;
        let east_state = hook(&test, &EAST_HOOK).await?;
        test.assert_true(
            wire_state.powered && west_state.powered && east_state.powered,
            "Expected tripwire and both tripwire hooks to become powered on entity collision",
        )
    })?;
    Ok(())
}

/// The entity starts and ends its tick outside the string.
pub(super) async fn test_tripwire_notices_a_fast_entity(
    test: GameTestContext,
) -> GameTestResult<()> {
    build_tripwire(&test).await?;
    test.set_block_default(&BlockPos::new(2, 1, 4), &Block::STONE)
        .await?;
    let world = server_world(&test)?;
    let start = test.absolute_vec(Vector3::new(2.5, 1.0, 0.5));
    let end = test.absolute_vec(Vector3::new(2.5, 1.0, 3.5));
    let stand = Entity::new(world.clone(), start, &EntityType::ARMOR_STAND);
    stand.set_velocity(end - start);
    test.assert_true(
        world.spawn_entity(Arc::new(ArmorStandEntity::new(stand))),
        "Could not spawn the armor stand",
    )?;
    test.run_after_delay(3, |test| async move {
        let wire = TripwireLikeProperties::from_state_id(test.block_state_id(&WIRE).await);
        test.assert_true(wire.powered, "The armor stand passed the string unnoticed")?;
        test.succeed();
        Ok(())
    });
    Ok(())
}

/// Cutting the string with shears must not set the hooks off; breaking it any other way does.
pub(super) async fn test_tripwire_cut_with_shears(test: GameTestContext) -> GameTestResult<()> {
    build_tripwire(&test).await?;
    let cutter = test
        .spawn_simulated_player("Cutter", Vector3::new(2.5, 1.0, 0.5), GameMode::Survival)
        .await?;
    cutter.set_permission_level(PermissionLvl::Four)?;
    cutter.set_held_item(Hand::Right, ItemStack::new(1, &Item::SHEARS))?;

    test.assert_true(
        cutter.break_block(&test.absolute_pos(&WIRE))?,
        "Cutting the tripwire failed",
    )?;
    let west_state = hook(&test, &WEST_HOOK).await?;
    let east_state = hook(&test, &EAST_HOOK).await?;
    test.assert_true(
        !west_state.powered && !east_state.powered,
        "Cutting the tripwire with shears set off its hooks",
    )?;
    test.assert_block_present(&WIRE, &Block::AIR).await?;
    test.assert_true(
        cutter.held_item(Hand::Right).get_damage() == 1,
        "Shears did not wear out on tripwire",
    )?;

    build_tripwire(&test).await?;
    cutter.set_held_item(Hand::Right, ItemStack::EMPTY.clone())?;
    test.assert_true(
        cutter.break_block(&test.absolute_pos(&WIRE))?,
        "Breaking the tripwire failed",
    )?;
    let west_state = hook(&test, &WEST_HOOK).await?;
    let east_state = hook(&test, &EAST_HOOK).await?;
    test.assert_true(
        west_state.powered && east_state.powered,
        "Breaking the tripwire by hand did not set off its hooks",
    )?;
    test.succeed();
    Ok(())
}

/// Taking one hook away releases the hook at the other end of the wire.
pub(super) async fn test_tripwire_hook_removal(test: GameTestContext) -> GameTestResult<()> {
    build_tripwire(&test).await?;
    let breaker = Arc::new(
        test.spawn_simulated_player("Breaker", Vector3::new(2.5, 1.0, 0.5), GameMode::Survival)
            .await?,
    );
    test.spawn_entity("minecraft:armor_stand", Vector3::new(2.5, 1.0, 2.5))
        .await?;

    test.run_after_delay(5, move |test| {
        let breaker = breaker.clone();
        async move {
            let east_state = hook(&test, &EAST_HOOK).await?;
            test.assert_true(
                east_state.attached && east_state.powered,
                "The armor stand did not set off the tripwire",
            )?;
            test.assert_true(
                breaker.break_block(&test.absolute_pos(&WEST_HOOK))?,
                "Breaking the tripwire hook failed",
            )?;
            let east_state = hook(&test, &EAST_HOOK).await?;
            test.assert_true(
                !east_state.attached && !east_state.powered,
                "The other hook stayed attached to a wire that ends in nothing",
            )?;
            test.succeed();
            Ok(())
        }
    });
    Ok(())
}
