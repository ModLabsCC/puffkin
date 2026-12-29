use std::sync::{Arc, Weak};

use arc_swap::ArcSwap;
use puffkin_blocks::redstone::redstone_wire::{get_connection_state, make_cross};
use puffkin_config::redstone::RedstoneMode;
use puffkin_config::world::LevelConfig;
use puffkin_content::CONTENT;
use puffkin_core::plugin::{
    BoxFuture, EventRwHandler,
    api::events::{EventPriority, block::block_physics::BlockPhysicsEvent},
};
use puffkin_core::{server::Server, world::World};
use puffkin_data::block_properties::RedstoneWireLikeProperties;
use puffkin_data::{Block, BlockDirection, BlockStateId, dimension::Dimension};
use puffkin_util::math::{position::BlockPos, vector2::Vector2};
use puffkin_util::random::{RandomImpl, legacy_rand::LegacyRand};
use puffkin_util::world_seed::Seed;
use puffkin_world::{chunk::ChunkData, level::Level, world::BlockFlags, world_info::LevelData};

use crate::test_support::load_entities;

const FLOOR: i32 = 64;
/// The circuits cross a chunk border.
const WEST: i32 = 4;
const NORTH: i32 = 4;
/// Long enough for power to run out.
const WIDTH: i32 = 24;
const LAYERS: i32 = 3;
const DEPTH: i32 = 4;

fn world(folder: &tempfile::TempDir, mode: RedstoneMode) -> Arc<World> {
    let mut config = LevelConfig::default();
    config.redstone.mode = mode;
    let dimension = Dimension::OVERWORLD;
    let world = Arc::new(World::load(
        Level::from_root_folder(&config, folder.path().to_path_buf(), 0, dimension.clone())
            .expect("open test level"),
        Arc::new(ArcSwap::from_pointee(LevelData::default(Seed(0)))),
        dimension,
        (CONTENT.blocks)(),
        CONTENT.mobs,
        Weak::new(),
    ));
    for x in 0..2 {
        let chunk = ChunkData::empty_sync(x, 0);
        world.level.loaded_chunks.insert(Vector2::new(x, 0), chunk);
    }
    world
}

fn random_position(random: &mut LegacyRand) -> BlockPos {
    BlockPos::new(
        WEST + random.next_bounded_i32(WIDTH),
        FLOOR + random.next_bounded_i32(LAYERS),
        NORTH + random.next_bounded_i32(DEPTH),
    )
}

/// Dust, what it stands on, what blocks it and what powers it are placed and removed at random.
/// Whatever order the updates run in, the dust has to end up the same.
#[tokio::test]
async fn both_modes_give_dust_the_same_power() {
    let folders = [tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap()];
    let worlds = [
        world(&folders[0], RedstoneMode::Vanilla),
        world(&folders[1], RedstoneMode::Optimized),
    ];
    let mut random = LegacyRand::from_seed(1);
    let place = |pos: &BlockPos, block: &Block| {
        for world in &worlds {
            let state = if block == &Block::REDSTONE_WIRE {
                get_connection_state(world, make_cross(0), pos).to_state_id(block)
            } else {
                block.default_state.id
            };
            world.set_block_state(pos, state, BlockFlags::NOTIFY_ALL);
        }
    };
    for x in 0..WIDTH {
        for z in 0..DEPTH {
            place(
                &BlockPos::new(WEST + x, FLOOR - 1, NORTH + z),
                &Block::STONE,
            );
        }
    }

    let mut powers = [0; 16];
    for step in 0..6000 {
        let pos = random_position(&mut random);
        let block = match random.next_bounded_i32(64) {
            0..44 => &Block::REDSTONE_WIRE,
            44..55 => &Block::AIR,
            55..60 => &Block::STONE,
            60..63 => &Block::GLASS,
            _ => &Block::REDSTONE_BLOCK,
        };
        // Dust needs a block below, and placing it again would only reset its power.
        let old = worlds[0].get_block(&pos);
        let below = worlds[0].get_block_state(&pos.down());
        if old == block
            || block == &Block::REDSTONE_WIRE && !below.is_side_solid(BlockDirection::Up)
        {
            continue;
        }
        place(&pos, block);
        for x in 0..WIDTH {
            for y in 0..LAYERS {
                for z in 0..DEPTH {
                    let at = BlockPos::new(WEST + x, FLOOR + y, NORTH + z);
                    let [vanilla, optimized] = [0, 1].map(|i| worlds[i].get_block_state_id(&at));
                    assert_eq!(
                        optimized, vanilla,
                        "{at:?} after step {step}, {} at {pos:?}",
                        block.name
                    );
                    if Block::from_state_id(vanilla) == &Block::REDSTONE_WIRE {
                        powers[usize::from(
                            RedstoneWireLikeProperties::from_state_id(vanilla).power,
                        )] += 1;
                    }
                }
            }
        }
    }
    // The circuits were large enough for every power.
    assert!(powers.iter().all(|&count| count > 100), "{powers:?}");
}

struct Listener;

impl EventRwHandler<BlockPhysicsEvent> for Listener {
    fn handle<'a>(
        &'a self,
        _server: &'a Arc<Server>,
        _event: &'a mut BlockPhysicsEvent,
    ) -> BoxFuture<'a, ()> {
        Box::pin(std::future::ready(()))
    }
}

/// Neighbour updates that can't do anything are skipped unless a plugin listens to them. Random
/// circuits have to do the same with and without a listener.
#[tokio::test(flavor = "multi_thread")]
async fn skipped_updates_would_have_done_nothing() {
    const BLOCKS: [&Block; 12] = [
        &Block::AIR,
        &Block::STONE,
        &Block::GLASS,
        &Block::REDSTONE_BLOCK,
        &Block::REDSTONE_TORCH,
        &Block::REDSTONE_WALL_TORCH,
        &Block::REPEATER,
        &Block::COMPARATOR,
        &Block::OBSERVER,
        &Block::LEVER,
        &Block::REDSTONE_LAMP,
        &Block::TRAPPED_CHEST,
    ];
    let folders = [tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap()];
    let mut servers = Vec::new();
    for folder in &folders {
        servers.push(crate::test_support::server(folder).await.unwrap());
    }
    servers[1]
        .plugin_manager
        .register_blocking(Arc::new(Listener), EventPriority::Normal, None);
    let worlds = [0, 1].map(|index: usize| servers[index].worlds.load()[0].clone());
    let chunks = [Vector2::new(0, 0), Vector2::new(1, 0)];
    for world in &worlds {
        for chunk in chunks {
            let data = ChunkData::empty_sync(chunk.x, chunk.y);
            world.level.insert_loaded_chunk(chunk, data);
            load_entities(world, chunk);
        }
        *world.active_chunks.write().unwrap() = Arc::new(chunks.into_iter().collect());
    }

    let mut random = LegacyRand::from_seed(1);
    let mut changes = 0;
    let mut states: Vec<BlockStateId> = Vec::new();
    for step in 0..1000 {
        let pos = random_position(&mut random);
        let block = if random.next_bounded_i32(5) < 3 {
            &Block::REDSTONE_WIRE
        } else {
            BLOCKS[random.next_bounded_i32(BLOCKS.len() as i32) as usize]
        };
        let state = block.states[random.next_bounded_i32(block.states.len() as i32) as usize].id;
        for world in &worlds {
            if block == &Block::REDSTONE_WIRE {
                world.set_block_state(
                    &pos.down(),
                    Block::STONE.default_state.id,
                    BlockFlags::NOTIFY_ALL,
                );
            }
            world.set_block_state(&pos, state, BlockFlags::NOTIFY_ALL);
        }
        for tick in 0..3 {
            let [all, with_skips] = [1, 0].map(|index: usize| {
                let world = &worlds[index];
                let mut states = Vec::new();
                for x in 0..WIDTH {
                    for y in -1..LAYERS {
                        for z in 0..DEPTH {
                            let at = BlockPos::new(WEST + x, FLOOR + y, NORTH + z);
                            states.push(world.get_block_state_id(&at));
                        }
                    }
                }
                world.tick_chunks();
                states
            });
            assert_eq!(
                with_skips, all,
                "{tick} ticks after step {step}, {} at {pos:?}",
                block.name
            );
            changes += usize::from(states != all);
            states = all;
        }
    }
    // The circuits went on by themselves.
    assert!(changes > 1000, "{changes}");
    for server in servers {
        server.shutdown().await;
    }
}
