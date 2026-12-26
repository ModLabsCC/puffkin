use std::sync::Arc;

use puffkin_core::world::{World, WorldPortal};
use puffkin_data::tag::{self, Taggable};
use puffkin_data::{Block, BlockDirection};
use puffkin_util::math::{position::BlockPos, vector2::Vector2};
use puffkin_world::{chunk::ChunkData, world::BlockFlags};

use crate::test_support;

const GROUND: BlockPos = BlockPos::new(8, 64, 8);
/// More than enough for a chance of 45 %.
const ATTEMPTS: usize = 200;

/// A world with a floor of `floor` in its first chunk.
fn world(folder: &tempfile::TempDir, floor: &Block) -> Arc<World> {
    let world = test_support::world(folder);
    let portal = Arc::new(WorldPortal(world.clone()));
    world.level.world_portal.store(Arc::new(Some(portal)));
    for x in -1..=1 {
        for z in -1..=1 {
            let chunk = ChunkData::empty_sync(x, z);
            world.level.loaded_chunks.insert(Vector2::new(x, z), chunk);
        }
    }
    for x in -2..=2 {
        for z in -2..=2 {
            let pos = GROUND.add(x, 0, z);
            world.set_block_state(&pos, floor.default_state.id, BlockFlags::NOTIFY_LISTENERS);
        }
    }
    world
}

fn bone_meal(world: &Arc<World>, pos: BlockPos) {
    let (block, state) = world.get_block_and_state(&pos);
    world.block_registry.bone_meal(block, world, &pos, state.id);
}

#[tokio::test]
async fn crimson_nylium_grows_vegetation() {
    let folder = tempfile::tempdir().unwrap();
    let world = world(&folder, &Block::CRIMSON_NYLIUM);
    bone_meal(&world, GROUND);
    let grown = (-2..=2)
        .flat_map(|x| (-2..=2).map(move |z| GROUND.add(x, 1, z)))
        .filter(|pos| !world.get_block_state(pos).is_air())
        .count();
    assert!(grown > 0);
    world.level.shutdown().await;
}

/// The tree gives its leaves their distance to the trunk. Those inside of it keep that distance,
/// because nothing next to them changes any more.
#[tokio::test]
async fn leaves_inside_of_a_grown_tree_do_not_tick() {
    let folder = tempfile::tempdir().unwrap();
    let world = world(&folder, &Block::DIRT);
    let sapling = GROUND.up();
    let state = Block::POPLAR_SAPLING.default_state.id;
    world.set_block_state(&sapling, state, BlockFlags::NOTIFY_LISTENERS);
    for _ in 0..ATTEMPTS {
        if world.get_block(&sapling) != &Block::POPLAR_SAPLING {
            break;
        }
        bone_meal(&world, sapling);
    }
    assert_eq!(world.get_block(&sapling), &Block::POPLAR_LOG);

    let leaves: Vec<_> = (-8..=8)
        .flat_map(|x| (-8..=8).flat_map(move |z| (1..=16).map(move |y| GROUND.add(x, y, z))))
        .filter(|pos| world.get_block(pos).has_tag(&tag::Block::MINECRAFT_LEAVES))
        .filter(|pos| {
            let beside = |direction: BlockDirection| pos.offset(direction.to_offset());
            (BlockDirection::all().into_iter())
                .all(|direction| !world.get_block_state(&beside(direction)).is_air())
        })
        .collect();
    assert!(!leaves.is_empty());
    for pos in leaves {
        let block = world.get_block(&pos);
        assert!(!world.is_block_tick_scheduled(&pos, block), "{pos:?}");
    }
    world.level.shutdown().await;
}
