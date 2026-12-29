use puffkin_data::Block;
use puffkin_data::block_properties::{CrafterLikeProperties, Orientation};
use puffkin_data::item::Item;
use puffkin_gametest::{GameTestContext, GameTestError, GameTestResult};
use puffkin_util::math::{position::BlockPos, vector3::Vector3};
use puffkin_util::{GameMode, Hand};

/// The items of the pack `puffkin-items`, given, used, smelted and crafted.
pub async fn test_data_pack_items(test: GameTestContext) -> GameTestResult<()> {
    test.set_dimensions(7, 5, 7).await?;
    test.build_floor(7, 7, &Block::STONE).await?;
    Item::from_registry_key("puffkin_test:ruby").ok_or_else(|| {
        GameTestError::World("Run with --packs assets/tests/worldgen-datapacks".into())
    })?;

    let player = test
        .spawn_simulated_player("Ruby", Vector3::new(3.5, 1.0, 3.5), GameMode::Survival)
        .await?;
    test.execute_command(&BlockPos::new(3, 1, 3), "give @p puffkin_test:ruby_shears")
        .await?;
    let sheep = test
        .spawn_entity("minecraft:sheep", Vector3::new(4.5, 1.0, 3.5))
        .await?;
    player.interact_with(&sheep, Hand::Right)?;
    let shears = player.held_item(Hand::Right);
    test.assert_true(
        sheep.is_sheared()?
            && shears.item.registry_key == "puffkin_test:ruby_shears"
            && shears.get_damage() == 1
            && shears.get_max_damage() == Some(500),
        "Shears of a data pack do not shear like the vanilla ones",
    )?;

    let furnace = BlockPos::new(1, 1, 1);
    test.set_block_default(&furnace, &Block::FURNACE).await?;
    test.set_container_item(&furnace, 0, "puffkin_test:raw_ruby", 1)
        .await?;
    test.set_container_item(&furnace, 1, "minecraft:coal", 1)
        .await?;

    let crafter = BlockPos::new(1, 1, 5);
    let chest = crafter.up();
    let mut properties = CrafterLikeProperties::default(&Block::CRAFTER);
    properties.orientation = Orientation::UpNorth;
    test.set_block(&crafter, properties.to_state_id(&Block::CRAFTER))
        .await?;
    test.set_block_default(&chest, &Block::CHEST).await?;
    for slot in [0, 1] {
        test.set_container_item(&crafter, slot, "puffkin_test:ruby", 1)
            .await?;
    }
    test.set_block_default(&crafter.down(), &Block::REDSTONE_BLOCK)
        .await?;

    test.succeed_when(move |test| async move {
        test.assert_container_contains_count(&furnace, "puffkin_test:ruby", 1)
            .await?;
        test.assert_container_contains_count(&chest, "puffkin_test:ruby_shears", 1)
            .await
    })
}
