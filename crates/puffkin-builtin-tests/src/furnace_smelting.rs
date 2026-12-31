use std::sync::Arc;

use puffkin_core::{
    plugin::{BoxFuture, EventRwHandler, inventory::FurnaceSmeltEvent},
    server::Server,
};
use puffkin_data::{
    Block, block_properties::FurnaceLikeProperties, item::Item, item_stack::ItemStack,
    recipes::RecipeCategoryTypes,
};
use puffkin_gametest::{GameTestContext, GameTestResult};
use puffkin_protocol::codec::recipe::{DynamicRecipe, OwnedCookingRecipe, OwnedCookingRecipeType};
use puffkin_util::math::position::BlockPos;

use super::{TestEventHandlers, add_test_recipe, set_test_items, test_ingredient, test_result};

pub async fn test_furnace_ignites_and_smelts(test: GameTestContext) -> GameTestResult<()> {
    test.set_dimensions(3, 4, 3).await?;
    test.build_floor(3, 3, &Block::STONE).await?;

    let furnace_pos = BlockPos::new(1, 1, 1);
    test.set_block_default(&furnace_pos, &Block::FURNACE)
        .await?;

    // Slot 0 = input (raw_iron), Slot 1 = fuel (coal)
    test.set_container_item(&furnace_pos, 0, "minecraft:raw_iron", 1)
        .await?;
    test.set_container_item(&furnace_pos, 1, "minecraft:coal", 1)
        .await?;

    test.succeed_when(move |test| async move {
        let props = FurnaceLikeProperties::from_state_id(test.block_state_id(&furnace_pos).await);
        test.assert_true(
            props.lit,
            "Expected furnace to ignite (lit=true) when loaded with raw_iron and coal",
        )?;
        test.assert_container_contains_count(&furnace_pos, "minecraft:coal", 0)
            .await
    })?;
    Ok(())
}

pub async fn test_furnace_returns_empty_bucket_from_lava_bucket_fuel(
    test: GameTestContext,
) -> GameTestResult<()> {
    test.set_dimensions(3, 4, 3).await?;
    test.build_floor(3, 3, &Block::STONE).await?;

    let furnace_pos = BlockPos::new(1, 1, 1);
    test.set_block_default(&furnace_pos, &Block::FURNACE)
        .await?;
    test.set_container_item(&furnace_pos, 0, "minecraft:raw_iron", 1)
        .await?;
    test.set_container_item(&furnace_pos, 1, "minecraft:lava_bucket", 1)
        .await?;

    test.start_sequence()
        .then_wait_until(move |test| async move {
            test.assert_container_contains_count(&furnace_pos, "minecraft:lava_bucket", 0)
                .await?;
            test.assert_container_contains_count(&furnace_pos, "minecraft:bucket", 1)
                .await
        })
        .then_idle(1)
        .then_execute(move |test| async move {
            test.assert_container_contains_count(&furnace_pos, "minecraft:bucket", 1)
                .await
        })
        .then_succeed();
    Ok(())
}

/// Makes two gold ingots of everything in one furnace.
struct MakesGold(BlockPos);

impl EventRwHandler<FurnaceSmeltEvent> for MakesGold {
    fn handle<'a>(
        &'a self,
        _server: &'a Arc<Server>,
        event: &'a mut FurnaceSmeltEvent,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if event.block_pos == self.0 {
                event.result = ItemStack::new(2, &Item::GOLD_INGOT);
            }
        })
    }
}

pub async fn test_blast_furnace_makes_what_a_plugin_says(
    test: GameTestContext,
) -> GameTestResult<()> {
    test.set_dimensions(4, 4, 3).await?;
    test.build_floor(4, 3, &Block::STONE).await?;

    let changed = BlockPos::new(1, 1, 1);
    let unchanged = BlockPos::new(2, 1, 1);
    let handlers = Arc::new(TestEventHandlers::of(&test, &changed)?);
    handlers.register(Arc::new(MakesGold(test.absolute_pos(&changed))));
    for pos in [changed, unchanged] {
        test.set_block_default(&pos, &Block::BLAST_FURNACE).await?;
        test.set_container_item(&pos, 0, "minecraft:raw_iron", 2)
            .await?;
        test.set_container_item(&pos, 1, "minecraft:coal", 1)
            .await?;
    }

    test.start_sequence()
        .then_idle(210)
        .then_execute(move |test| {
            // The sequence keeps the listener until now.
            let handlers = handlers.clone();
            async move {
                for (pos, item, count) in [
                    (changed, "minecraft:gold_ingot", 4),
                    (changed, "minecraft:iron_ingot", 0),
                    (unchanged, "minecraft:gold_ingot", 0),
                    (unchanged, "minecraft:iron_ingot", 2),
                ] {
                    test.assert_container_contains_count(&pos, item, count)
                        .await?;
                    test.assert_container_contains_count(&pos, "minecraft:raw_iron", 0)
                        .await?;
                }
                drop(handlers);
                Ok(())
            }
        })
        .then_succeed();
    Ok(())
}

pub async fn test_smoker_takes_what_a_recipe_asks_for(test: GameTestContext) -> GameTestResult<()> {
    test.set_dimensions(4, 4, 3).await?;
    test.build_floor(4, 3, &Block::STONE).await?;

    let recipe = OwnedCookingRecipe {
        recipe_id: "puffkin_test:smoking".to_owned(),
        category: RecipeCategoryTypes::Misc,
        group: None,
        show_notification: false,
        ingredient: test_ingredient(&Item::STICK, 3),
        cooking_time: 20,
        experience: 0.0,
        result: test_result("minecraft:diamond"),
    };
    let recipe = OwnedCookingRecipeType::Smoking(recipe);
    add_test_recipe(&test, DynamicRecipe::Cooking(recipe))?;

    let named = BlockPos::new(1, 1, 1);
    let unnamed = BlockPos::new(2, 1, 1);
    for pos in [named, unnamed] {
        test.set_block_default(&pos, &Block::SMOKER).await?;
        test.set_container_item(&pos, 1, "minecraft:coal", 1)
            .await?;
    }
    set_test_items(&test, &named, 0, "minecraft:stick", 7).await?;
    test.set_container_item(&unnamed, 0, "minecraft:stick", 7)
        .await?;

    test.start_sequence()
        .then_idle(70)
        .then_execute(move |test| async move {
            for (pos, item, count) in [
                (named, "minecraft:diamond", 2),
                (named, "minecraft:stick", 1),
                (named, "minecraft:coal", 0),
                (unnamed, "minecraft:diamond", 0),
                (unnamed, "minecraft:stick", 7),
                (unnamed, "minecraft:coal", 1),
            ] {
                test.assert_container_contains_count(&pos, item, count)
                    .await?;
            }
            Ok(())
        })
        .then_succeed();
    Ok(())
}
