use std::sync::Arc;

use puffkin_config::redstone::{RedstoneConfig, RedstoneMode};
use puffkin_content::CONTENT;
use puffkin_core::{server::Server, world::World};
use puffkin_data::block_properties::{
    HorizontalFacing, RedstoneWallTorchProperties, RepeaterLikeProperties,
};
use puffkin_data::{Block, dimension::Dimension};
use puffkin_util::math::{position::BlockPos, vector2::Vector2};
use puffkin_world::{chunk::ChunkData, world::BlockFlags};

use crate::test_support::{load_entities, server_with};

const FLOOR: i32 = 64;
/// A tick of a second leaves enough time for every extra step.
const SLOW_GAME: f32 = 1.0;
/// Ticks this short are over before an extra step could start.
const FAST_GAME: f32 = 10000.0;

async fn test_server(
    folder: &tempfile::TempDir,
    hide_tick_rate: bool,
    game_rate: f32,
    redstone_rate: i64,
) -> (Arc<Server>, Arc<World>) {
    let server = server_with(folder, CONTENT, |config| {
        config.world.redstone = RedstoneConfig {
            mode: RedstoneMode::Optimized,
            hide_tick_rate,
        };
    })
    .await
    .expect("the test server must start");
    server.tick_rate_manager.set_tick_rate(&server, game_rate);
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    // As if it came from a saved world, because a hidden rule can't be changed.
    server.level_info.rcu(|info| {
        let mut info = (**info).clone();
        info.game_rules.redstone_tick_rate = redstone_rate;
        info
    });

    let chunk = Vector2::new(0, 0);
    world
        .level
        .loaded_chunks
        .insert(chunk, ChunkData::empty_sync(0, 0));
    world.forced_chunks.lock().unwrap().insert(chunk);
    world.update_active_chunks();
    load_entities(&world, chunk);
    for x in 0..16 {
        for z in 0..16 {
            place(&world, x, FLOOR - 1, z, &Block::STONE);
        }
    }
    (server, world)
}

fn place(world: &Arc<World>, x: i32, y: i32, z: i32, block: &Block) {
    set_state(world, x, y, z, block.default_state.id);
}

fn set_state(world: &Arc<World>, x: i32, y: i32, z: i32, state: puffkin_data::BlockStateId) {
    world.set_block_state(&BlockPos::new(x, y, z), state, BlockFlags::NOTIFY_ALL);
}

fn repeater(facing: HorizontalFacing, delay: u8) -> puffkin_data::BlockStateId {
    let mut repeater = RepeaterLikeProperties::default(&Block::REPEATER);
    repeater.facing = facing;
    repeater.delay = delay;
    repeater.to_state_id(&Block::REPEATER)
}

/// How many game ticks a signal needs through ten repeaters of two ticks each.
async fn ticks_through_repeaters(hide_tick_rate: bool, game_rate: f32, redstone_rate: i64) -> u32 {
    const REPEATERS: i32 = 10;
    let folder = tempfile::tempdir().unwrap();
    let (server, world) = test_server(&folder, hide_tick_rate, game_rate, redstone_rate).await;
    for x in 1..=REPEATERS {
        set_state(&world, x, FLOOR, 8, repeater(HorizontalFacing::West, 1));
    }
    place(&world, 0, FLOOR, 8, &Block::REDSTONE_BLOCK);
    let last = BlockPos::new(REPEATERS, FLOOR, 8);
    let mut ticks = 0;
    while !RepeaterLikeProperties::from_state_id(world.get_block_state_id(&last)).powered {
        assert!(ticks < 100, "the signal never arrived");
        server.tick_worlds();
        ticks += 1;
    }
    server.shutdown().await;
    ticks
}

#[tokio::test]
async fn repeaters_follow_the_redstone_tick_rate() {
    assert_eq!(ticks_through_repeaters(false, SLOW_GAME, 20).await, 20);
    assert_eq!(ticks_through_repeaters(false, SLOW_GAME, 40).await, 10);
    assert_eq!(ticks_through_repeaters(false, SLOW_GAME, 200).await, 2);
}

#[tokio::test]
async fn a_hidden_redstone_tick_rate_has_no_effect() {
    assert_eq!(ticks_through_repeaters(true, SLOW_GAME, 200).await, 20);
}

#[tokio::test]
async fn extra_redstone_steps_never_delay_the_game() {
    assert_eq!(ticks_through_repeaters(false, FAST_GAME, 200).await, 20);
}

/// A clock that vanilla's torches survive: the torch goes out every 12 ticks, five times in the
/// 60 that count. In game ticks, that is ten times at a rate of 40, and it would burn out.
#[tokio::test]
async fn torches_do_not_burn_out_at_a_higher_rate() {
    let folder = tempfile::tempdir().unwrap();
    let (server, world) = test_server(&folder, false, SLOW_GAME, 40).await;
    for (x, z) in [(6, 7), (5, 7), (5, 6)] {
        place(&world, x, FLOOR, z, &Block::REDSTONE_WIRE);
    }
    set_state(&world, 6, FLOOR, 6, repeater(HorizontalFacing::North, 2));
    place(&world, 5, FLOOR, 5, &Block::STONE);
    let mut torch = RedstoneWallTorchProperties::default(&Block::REDSTONE_WALL_TORCH);
    torch.facing = HorizontalFacing::East;
    let torch = torch.to_state_id(&Block::REDSTONE_WALL_TORCH);
    set_state(&world, 6, FLOOR, 5, torch);

    let torch = BlockPos::new(6, FLOOR, 5);
    let mut changes = 0;
    let mut was_lit = true;
    for tick in 0..120 {
        server.tick_worlds();
        let state = world.get_block_state_id(&torch);
        let lit = RedstoneWallTorchProperties::from_state_id(state).lit;
        // A burnt out torch stays dark for 160 ticks.
        if tick >= 60 && lit != was_lit {
            changes += 1;
        }
        was_lit = lit;
    }
    server.shutdown().await;
    assert_eq!(changes, 20);
}
