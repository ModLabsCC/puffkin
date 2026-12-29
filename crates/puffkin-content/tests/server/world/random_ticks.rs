use std::sync::Arc;

use puffkin_blocks::{ice::IceBlock, iron_bars::IronBarsBlock};
use puffkin_content::CONTENT;
use puffkin_core::block::registry::BlockRegistry;
use puffkin_core::block::{BlockBehaviour, BlockMetadata, GetStateForNeighborUpdateArgs};
use puffkin_core::{content::Content, world::MAX_LIGHT_LEVEL};
use puffkin_data::{Block, BlockId, BlockStateId};
use puffkin_util::math::{position::BlockPos, vector2::Vector2};
use puffkin_world::chunk::{ChunkData, format::LightContainer};

/// Bars that take longer to look at a neighbor, so that hardly any overlap goes unnoticed.
struct SlowBars;

impl BlockMetadata for SlowBars {
    fn ids() -> Box<[BlockId]> {
        [BlockId::IRON_BARS].into()
    }
}

impl BlockBehaviour for SlowBars {
    fn get_state_for_neighbor_update(
        &self,
        args: GetStateForNeighborUpdateArgs<'_>,
    ) -> BlockStateId {
        let state = IronBarsBlock.get_state_for_neighbor_update(args);
        for _ in 0..300 {
            std::hint::spin_loop();
        }
        state
    }
}

/// Bars let go of ice that melts next to them. If several blocks around them melt in the same
/// tick, they have to notice each one.
#[tokio::test]
async fn neighbors_notice_every_random_tick() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let content = Content {
        blocks: || {
            let mut blocks = BlockRegistry::default();
            blocks.register(IceBlock);
            blocks.register(SlowBars);
            Arc::new(blocks)
        },
        ..CONTENT
    };
    let world = puffkin_test_support::world(&folder, content);
    // Four chunks that meet at a corner, because ticks also reach across the borders.
    let chunks = [(-1, -1), (-1, 0), (0, -1), (0, 0)].map(|(x, z)| Vector2::new(x, z));
    for pos in chunks {
        let chunk = ChunkData::empty_sync(pos.x, pos.y);
        chunk.light_engine.lock().unwrap().block_light =
            vec![LightContainer::Empty(MAX_LIGHT_LEVEL); chunk.section.count].into();
        world.level.insert_loaded_chunk(pos, chunk);
    }
    *world.active_chunks.write().unwrap() = Arc::new(chunks.into_iter().collect());

    world.level_info.rcu(|info| {
        let mut info = info.as_ref().clone();
        info.game_rules.random_tick_speed = 4096;
        info
    });
    let (ice, bars): (Vec<_>, Vec<_>) = (64..66)
        .flat_map(|y| (-16..16).flat_map(move |x| (-16..16).map(move |z| BlockPos::new(x, y, z))))
        .partition(|pos| (pos.0.x + pos.0.y + pos.0.z) % 2 == 0);

    for _ in 0..8 {
        for pos in &ice {
            let state = Block::ICE.default_state.id;
            world.level.set_block_state(pos, state);
        }
        for pos in &bars {
            let state = world.update_from_neighbor_shapes(Block::IRON_BARS.default_state.id, pos);
            world.level.set_block_state(pos, state);
        }
        world.tick_chunks();
        assert!(ice.iter().any(|pos| world.get_block(pos) == &Block::WATER));
        let outdated = bars.iter().filter(|pos| {
            let state = world.get_block_state_id(pos);
            world.update_from_neighbor_shapes(state, pos) != state
        });
        assert_eq!(outdated.count(), 0);
    }
    world.level.shutdown().await;
    Ok(())
}
