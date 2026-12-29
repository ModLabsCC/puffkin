use puffkin_data::Block;
use puffkin_data::biome::Biome;
use puffkin_gametest::{GameTestContext, GameTestError, GameTestResult};
use puffkin_util::math::position::BlockPos;

/// The biome of the pack `puffkin-biomes` and its feature.
pub async fn test_data_pack_biomes(test: GameTestContext) -> GameTestResult<()> {
    // `/place feature` needs the chunks 16 blocks around it.
    test.set_dimensions(33, 5, 33).await?;
    Biome::from_name("puffkin_test:quarry").ok_or_else(|| {
        GameTestError::World("Run with --packs assets/tests/worldgen-datapacks".into())
    })?;

    let pos = BlockPos::new(16, 1, 16);
    // The biome of a block can be the one of a neighbouring 4x4x4 cell.
    test.execute_command(&pos, "fillbiome ~-4 ~-4 ~-4 ~4 ~4 ~4 puffkin_test:quarry")
        .await?;
    test.execute_command(
        &pos,
        "execute if biome ~ ~ ~ puffkin_test:quarry run place feature puffkin_test:ruby_block",
    )
    .await?;

    test.succeed_when(move |test| async move {
        test.assert_block_present(&pos, &Block::REDSTONE_BLOCK)
            .await
    })
}
