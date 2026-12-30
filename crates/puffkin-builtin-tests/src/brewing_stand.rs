use std::sync::Arc;

use puffkin_core::{
    plugin::{BoxFuture, EventRwHandler, inventory::BrewEvent},
    server::Server,
};
use puffkin_data::{Block, item::Item, item_stack::ItemStack};
use puffkin_gametest::{GameTestContext, GameTestResult};
use puffkin_util::math::position::BlockPos;

use super::TestEventHandlers;

pub async fn test_brewing_returns_glass_bottle_from_dragon_breath(
    test: GameTestContext,
) -> GameTestResult<()> {
    test.set_dimensions(3, 4, 3).await?;
    test.build_floor(3, 3, &Block::STONE).await?;

    let stand_pos = BlockPos::new(1, 1, 1);
    test.set_block_default(&stand_pos, &Block::BREWING_STAND)
        .await?;

    test
        .execute_command(
            &stand_pos,
            "item replace block ~ ~ ~ container.0 with minecraft:splash_potion[minecraft:potion_contents={potion:\"minecraft:water\"}]",
        )
        .await?;
    test.set_container_item(&stand_pos, 4, "minecraft:blaze_powder", 1)
        .await?;
    test.set_container_item(&stand_pos, 3, "minecraft:dragon_breath", 1)
        .await?;

    test.start_sequence()
        .then_idle(410)
        .then_execute(move |test| async move {
            test.assert_container_contains_count(&stand_pos, "minecraft:lingering_potion", 1)
                .await?;
            test.assert_container_contains_count(&stand_pos, "minecraft:dragon_breath", 0)
                .await?;
            test.assert_container_contains_count(&stand_pos, "minecraft:blaze_powder", 0)
                .await?;
            test.assert_container_contains_count(&stand_pos, "minecraft:glass_bottle", 1)
                .await
        })
        .then_succeed();
    Ok(())
}

/// Turns the first bottle of one brewing stand into honey and leaves the others to the recipe.
struct MakesHoney(BlockPos);

impl EventRwHandler<BrewEvent> for MakesHoney {
    fn handle<'a>(
        &'a self,
        _server: &'a Arc<Server>,
        event: &'a mut BrewEvent,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if event.block_pos == self.0 {
                event.results[0] = ItemStack::new(1, &Item::HONEY_BOTTLE);
            }
        })
    }
}

pub async fn test_brewing_stand_makes_what_a_plugin_says(
    test: GameTestContext,
) -> GameTestResult<()> {
    test.set_dimensions(4, 4, 3).await?;
    test.build_floor(4, 3, &Block::STONE).await?;

    let changed = BlockPos::new(1, 1, 1);
    let unchanged = BlockPos::new(2, 1, 1);
    let handlers = Arc::new(TestEventHandlers::of(&test, &changed)?);
    handlers.register(Arc::new(MakesHoney(test.absolute_pos(&changed))));
    for pos in [changed, unchanged] {
        test.set_block_default(&pos, &Block::BREWING_STAND).await?;
        for slot in 0..2 {
            test.execute_command(
                &pos,
                &format!("item replace block ~ ~ ~ container.{slot} with minecraft:splash_potion[minecraft:potion_contents={{potion:\"minecraft:water\"}}]"),
            )
            .await?;
        }
        test.set_container_item(&pos, 4, "minecraft:blaze_powder", 1)
            .await?;
        test.set_container_item(&pos, 3, "minecraft:dragon_breath", 1)
            .await?;
    }

    test.start_sequence()
        .then_idle(410)
        .then_execute(move |test| {
            // The sequence keeps the listener until now.
            let handlers = handlers.clone();
            async move {
                for (pos, honey) in [(changed, 1), (unchanged, 0)] {
                    test.assert_container_contains_count(&pos, "minecraft:honey_bottle", honey)
                        .await?;
                    test.assert_container_contains_count(
                        &pos,
                        "minecraft:lingering_potion",
                        2 - honey,
                    )
                    .await?;
                    test.assert_container_contains_count(&pos, "minecraft:dragon_breath", 0)
                        .await?;
                }
                drop(handlers);
                Ok(())
            }
        })
        .then_succeed();
    Ok(())
}
