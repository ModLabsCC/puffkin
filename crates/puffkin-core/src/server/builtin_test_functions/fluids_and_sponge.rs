use puffkin_data::{
    Block,
    block_properties::{OakFenceLikeProperties, OakLeavesLikeProperties},
    fluid::{Falling, FlowingFluidProperties, Fluid, Level},
};
use puffkin_gametest::{GameTestContext, GameTestResult};
use puffkin_util::math::position::BlockPos;

pub(super) async fn test_water_lava_interactions(test: GameTestContext) -> GameTestResult<()> {
    test.set_dimensions(7, 4, 5).await?;
    test.build_floor(7, 5, &Block::STONE).await?;

    for x in 0..7 {
        for z in 0..5 {
            if x == 0 || x == 6 || z == 0 || z == 4 || x == 3 {
                test.set_block_default(&BlockPos::new(x, 1, z), &Block::STONE)
                    .await?;
            }
        }
    }

    let water_pos = BlockPos::new(1, 1, 1);
    let lava_obsidian_pos = BlockPos::new(2, 1, 1);
    test.set_block_default(&water_pos, &Block::WATER).await?;
    test.set_block_default(&lava_obsidian_pos, &Block::LAVA)
        .await?;
    test.assert_block_present(&lava_obsidian_pos, &Block::OBSIDIAN)
        .await?;

    let lava_cobble_pos = BlockPos::new(2, 1, 3);
    let water_adj_pos = BlockPos::new(1, 1, 3);
    let flowing_lava = FlowingFluidProperties {
        level: Level::L2,
        falling: Falling::False,
    }
    .to_state_id(&Fluid::LAVA);
    test.set_block_default(&water_adj_pos, &Block::WATER)
        .await?;
    test.set_block(&lava_cobble_pos, flowing_lava).await?;
    test.assert_block_present(&lava_cobble_pos, &Block::COBBLESTONE)
        .await?;

    let soul_soil_pos = BlockPos::new(4, 0, 2);
    let basalt_pos = BlockPos::new(4, 1, 2);
    let blue_ice_pos = BlockPos::new(5, 1, 2);
    test.set_block_default(&soul_soil_pos, &Block::SOUL_SOIL)
        .await?;
    test.set_block_default(&blue_ice_pos, &Block::BLUE_ICE)
        .await?;
    test.set_block(&basalt_pos, flowing_lava).await?;
    test.assert_block_present(&basalt_pos, &Block::BASALT)
        .await?;

    test.succeed();
    Ok(())
}

/// Walls in a `size` x `size` area at `height`, so water in it can't run off.
async fn build_basin(test: &GameTestContext, size: i32, height: i32) -> GameTestResult<()> {
    for x in 0..size {
        for z in 0..size {
            if x == 0 || x == size - 1 || z == 0 || z == size - 1 {
                test.set_block_default(&BlockPos::new(x, height, z), &Block::STONE)
                    .await?;
            }
        }
    }
    Ok(())
}

pub(super) async fn test_waterlogged_leaves_hold_their_water(
    test: GameTestContext,
) -> GameTestResult<()> {
    test.set_dimensions(5, 4, 5).await?;
    test.build_floor(5, 5, &Block::STONE).await?;
    build_basin(&test, 5, 1).await?;

    let leaves = BlockPos::new(2, 1, 2);
    let mut props = OakLeavesLikeProperties::default(&Block::OAK_LEAVES);
    props.persistent = true;
    props.waterlogged = true;
    test.set_block(&leaves, props.to_state_id(&Block::OAK_LEAVES))
        .await?;

    test.start_sequence()
        .then_idle(12)
        .then_execute(move |test| async move {
            let state_id = test.block_state_id(&leaves).await;
            test.assert_true(
                state_id.is_waterlogged(),
                "Expected the leaves to stay waterlogged",
            )?;
            for side in [leaves.north(), leaves.south(), leaves.west(), leaves.east()] {
                test.assert_block_present(&side, &Block::AIR).await?;
            }
            Ok(())
        })
        .then_succeed();
    Ok(())
}

pub(super) async fn test_water_source_spreads_over_still_water(
    test: GameTestContext,
) -> GameTestResult<()> {
    test.set_dimensions(5, 4, 5).await?;
    test.build_floor(5, 5, &Block::STONE).await?;
    build_basin(&test, 5, 1).await?;
    build_basin(&test, 5, 2).await?;
    for x in 1..4 {
        for z in 1..4 {
            test.set_block_default(&BlockPos::new(x, 1, z), &Block::WATER)
                .await?;
        }
    }
    let source = BlockPos::new(2, 2, 2);
    test.set_block_default(&source, &Block::WATER).await?;

    test.start_sequence()
        .then_idle(8)
        .then_execute(move |test| async move {
            for side in [source.north(), source.south(), source.west(), source.east()] {
                test.assert_block_present(&side, &Block::WATER).await?;
            }
            Ok(())
        })
        .then_succeed();
    Ok(())
}

pub(super) async fn test_slab_between_water_sources_is_waterlogged(
    test: GameTestContext,
) -> GameTestResult<()> {
    test.set_dimensions(5, 4, 5).await?;
    test.build_floor(5, 5, &Block::STONE).await?;
    build_basin(&test, 5, 1).await?;
    for z in [1, 3] {
        for x in 1..4 {
            test.set_block_default(&BlockPos::new(x, 1, z), &Block::STONE)
                .await?;
        }
    }
    let slab = BlockPos::new(2, 1, 2);
    test.set_block_default(&slab, &Block::OAK_SLAB).await?;
    test.set_block_default(&slab.west(), &Block::WATER).await?;
    test.set_block_default(&slab.east(), &Block::WATER).await?;

    test.start_sequence()
        .then_idle(8)
        .then_execute(move |test| async move {
            let state_id = test.block_state_id(&slab).await;
            test.assert_true(
                state_id.to_block() == &Block::OAK_SLAB && state_id.is_waterlogged(),
                "Expected the slab to be waterlogged",
            )
        })
        .then_succeed();
    Ok(())
}

pub(super) async fn test_sponge_absorbs_water(test: GameTestContext) -> GameTestResult<()> {
    test.set_dimensions(5, 4, 5).await?;
    test.build_floor(5, 5, &Block::STONE).await?;

    for x in 0..5 {
        for z in 0..5 {
            if x == 0 || x == 4 || z == 0 || z == 4 {
                test.set_block_default(&BlockPos::new(x, 1, z), &Block::STONE)
                    .await?;
            }
        }
    }

    let water_1 = BlockPos::new(1, 1, 2);
    let water_2 = BlockPos::new(2, 1, 1);
    let water_3 = BlockPos::new(3, 1, 2);
    let sponge_pos = BlockPos::new(2, 1, 2);

    test.set_block_default(&water_1, &Block::WATER).await?;
    test.set_block_default(&water_2, &Block::WATER).await?;
    test.set_block_default(&water_3, &Block::WATER).await?;

    test.set_block_default(&sponge_pos, &Block::SPONGE).await?;

    test.assert_block_present(&sponge_pos, &Block::WET_SPONGE)
        .await?;
    test.assert_block_present(&water_1, &Block::AIR).await?;
    test.assert_block_present(&water_2, &Block::AIR).await?;
    test.assert_block_present(&water_3, &Block::AIR).await?;

    test.succeed();
    Ok(())
}

/// A block that changes its level ticks before the neighbors it updates, so the first block keeps
/// its level while the second one drains.
pub(super) async fn test_water_drains_in_order(test: GameTestContext) -> GameTestResult<()> {
    test.set_dimensions(8, 4, 3).await?;
    test.build_floor(8, 3, &Block::STONE).await?;
    for x in 0..8 {
        for z in 0..3 {
            if x == 0 || x == 7 || z != 1 {
                test.set_block_default(&BlockPos::new(x, 1, z), &Block::STONE)
                    .await?;
            }
        }
    }
    let source = BlockPos::new(1, 1, 1);
    test.set_block_default(&source, &Block::WATER).await?;
    let level = |level| {
        FlowingFluidProperties {
            level,
            falling: Falling::False,
        }
        .to_state_id(&Fluid::WATER)
    };
    test.start_sequence()
        .then_wait_until(move |test| async move {
            test.assert_block_state(&BlockPos::new(6, 1, 1), level(Level::L3))
                .await
        })
        .then_execute(
            move |test| async move { test.set_block_default(&source, &Block::STONE).await },
        )
        // The first block drains after 5 ticks, the second one after 10.
        .then_idle(12)
        .then_execute(move |test| async move {
            test.assert_block_state(&BlockPos::new(2, 1, 1), level(Level::L5))
                .await?;
            test.assert_block_state(&BlockPos::new(3, 1, 1), level(Level::L4))
                .await
        })
        .then_succeed();
    Ok(())
}

pub(super) async fn test_waterlogged_block_flows_after_an_update(
    test: GameTestContext,
) -> GameTestResult<()> {
    test.set_dimensions(5, 4, 5).await?;
    test.build_floor(5, 5, &Block::STONE).await?;
    build_basin(&test, 5, 1).await?;
    let fence = BlockPos::new(2, 1, 2);
    let side = BlockPos::new(1, 1, 2);
    let mut props = OakFenceLikeProperties::default(&Block::OAK_FENCE);
    props.waterlogged = true;
    test.set_block(&fence, props.to_state_id(&Block::OAK_FENCE))
        .await?;
    test.start_sequence()
        .then_idle(10)
        .then_execute(move |test| async move {
            test.assert_block_present(&side, &Block::AIR).await?;
            test.set_block_default(&BlockPos::new(2, 2, 2), &Block::STONE)
                .await
        })
        .then_wait_until(move |test| async move {
            test.assert_block_present(&side, &Block::WATER).await
        })
        .then_succeed();
    Ok(())
}

pub(super) async fn test_sponge_absorbs_plants_and_waterlogged_blocks(
    test: GameTestContext,
) -> GameTestResult<()> {
    test.set_dimensions(5, 4, 5).await?;
    test.build_floor(5, 5, &Block::STONE).await?;
    build_basin(&test, 5, 1).await?;
    let slab = BlockPos::new(1, 1, 2);
    let dry = Block::OAK_SLAB.default_state.id;
    let waterlogged = Block::OAK_SLAB
        .set_waterlogged(dry, true)
        .ok_or_else(|| test.fail("An oak slab holds water"))?;
    test.set_block(&slab, waterlogged).await?;
    // Behind the slab, so the search has to continue through it.
    let water = BlockPos::new(1, 1, 1);
    test.set_block_default(&water, &Block::WATER).await?;
    let seagrass = BlockPos::new(3, 1, 2);
    test.set_block_default(&seagrass, &Block::SEAGRASS).await?;

    let sponge = BlockPos::new(2, 1, 2);
    test.set_block_default(&sponge, &Block::SPONGE).await?;
    test.assert_block_present(&sponge, &Block::WET_SPONGE)
        .await?;
    test.assert_block_present(&water, &Block::AIR).await?;
    test.assert_block_present(&seagrass, &Block::AIR).await?;
    test.assert_block_state(&slab, dry).await?;
    test.succeed();
    Ok(())
}

pub(super) async fn test_concrete_powder_hardens_at_the_water_surface(
    test: GameTestContext,
) -> GameTestResult<()> {
    test.set_dimensions(3, 7, 3).await?;
    test.build_floor(3, 3, &Block::STONE).await?;
    for y in 1..=2 {
        build_basin(&test, 3, y).await?;
        test.set_block_default(&BlockPos::new(1, y, 1), &Block::WATER)
            .await?;
    }
    test.set_block_default(&BlockPos::new(1, 5, 1), &Block::WHITE_CONCRETE_POWDER)
        .await?;
    test.succeed_when(move |test| async move {
        test.assert_block_present(&BlockPos::new(1, 2, 1), &Block::WHITE_CONCRETE)
            .await?;
        test.assert_block_present(&BlockPos::new(1, 1, 1), &Block::WATER)
            .await
    })?;
    Ok(())
}
