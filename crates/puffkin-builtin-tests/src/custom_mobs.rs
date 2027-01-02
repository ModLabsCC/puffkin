use puffkin_data::Block;
use puffkin_data::entity::EntityType;
use puffkin_gametest::{GameTestContext, GameTestError, GameTestResult};
use puffkin_util::math::{position::BlockPos, vector3::Vector3};
use puffkin_util::{GameMode, Hand};

const GOLEM: &str = "puffkin_test:stone_golem";
const HUSK: &str = "minecraft:husk";

/// The mob of the pack `puffkin-mobs`, which is a husk with its own health, egg, loot and tag.
pub async fn test_data_pack_mobs(test: GameTestContext) -> GameTestResult<()> {
    test.set_dimensions(7, 5, 7).await?;
    test.build_floor(7, 7, &Block::STONE).await?;
    EntityType::from_name(GOLEM).ok_or_else(|| {
        GameTestError::World("Run with --packs assets/tests/worldgen-datapacks".into())
    })?;

    let middle = BlockPos::new(3, 1, 3);
    for mob in [GOLEM, HUSK] {
        let command = format!("summon {mob} ~ ~ ~ {{NoAI:1b}}");
        test.execute_command(&middle, &command).await?;
    }
    let player = test
        .spawn_simulated_player("Golem", Vector3::new(3.5, 1.0, 5.5), GameMode::Survival)
        .await?;
    let give = format!("give @p {GOLEM}_spawn_egg");
    test.execute_command(&BlockPos::new(3, 1, 5), &give).await?;
    player.use_block(&test.absolute_pos(&BlockPos::new(1, 0, 3)), Hand::Right)?;
    test.assert_entities_present(GOLEM, 2).await?;
    test.assert_entities_present(HUSK, 1).await?;

    // Commands don't take one for the other.
    test.execute_command(&middle, "kill @e[type=husk,distance=..4]")
        .await?;
    test.execute_command(
        &middle,
        "damage @e[type=#puffkin_test:golems,distance=..1,limit=1] 30",
    )
    .await?;
    test.assert_entities_present(GOLEM, 2).await?;
    // Nobody is left who could pick up what they drop.
    test.execute_command(&BlockPos::new(3, 1, 5), "gamemode spectator @p")
        .await?;
    test.execute_command(&middle, &format!("kill @e[type={GOLEM},distance=..4]"))
        .await?;

    test.succeed_when(move |test| async move {
        test.assert_entity_not_present(GOLEM).await?;
        test.assert_entity_not_present(HUSK).await?;
        test.assert_item_entity_count("minecraft:diamond", &middle, 4.0, 2)
            .await
    })
}
