use pumpkin_data::{
    Block,
    block_properties::{HorizontalFacing, TripwireHookLikeProperties, TripwireLikeProperties},
    item::Item,
    item_stack::ItemStack,
};
use pumpkin_gametest::{GameTestContext, GameTestResult};
use pumpkin_util::{
    GameMode, Hand, PermissionLvl,
    math::{position::BlockPos, vector3::Vector3},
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
    test.set_block(
        &WEST_HOOK,
        west_hook_props.to_state_id(&Block::TRIPWIRE_HOOK),
    )
    .await?;

    let mut east_hook_props = TripwireHookLikeProperties::default(&Block::TRIPWIRE_HOOK);
    east_hook_props.facing = HorizontalFacing::West;
    test.set_block(
        &EAST_HOOK,
        east_hook_props.to_state_id(&Block::TRIPWIRE_HOOK),
    )
    .await?;

    let mut wire_props = TripwireLikeProperties::default(&Block::TRIPWIRE);
    wire_props.east = true;
    wire_props.west = true;
    test.set_block(&WIRE, wire_props.to_state_id(&Block::TRIPWIRE))
        .await
}

async fn hooks(test: &GameTestContext) -> (TripwireHookLikeProperties, TripwireHookLikeProperties) {
    (
        TripwireHookLikeProperties::from_state_id(test.block_state_id(&WEST_HOOK).await),
        TripwireHookLikeProperties::from_state_id(test.block_state_id(&EAST_HOOK).await),
    )
}

pub(super) async fn test_tripwire_entity_collision(test: GameTestContext) -> GameTestResult<()> {
    build_tripwire(&test).await?;
    test.spawn_entity("minecraft:armor_stand", Vector3::new(2.5, 1.0, 2.5))
        .await?;

    test.succeed_when(move |test| async move {
        let wire_state = TripwireLikeProperties::from_state_id(test.block_state_id(&WIRE).await);
        let (west_state, east_state) = hooks(&test).await;
        test.assert_true(
            wire_state.powered && west_state.powered && east_state.powered,
            "Expected tripwire and both tripwire hooks to become powered on entity collision",
        )
    })?;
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
    let (west_state, east_state) = hooks(&test).await;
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
    let (west_state, east_state) = hooks(&test).await;
    test.assert_true(
        west_state.powered && east_state.powered,
        "Breaking the tripwire by hand did not set off its hooks",
    )?;
    test.succeed();
    Ok(())
}
