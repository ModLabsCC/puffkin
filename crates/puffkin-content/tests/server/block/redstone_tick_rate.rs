use std::sync::Arc;
use std::time::{Duration, Instant};

use puffkin_config::redstone::{RedstoneConfig, RedstoneMode};
use puffkin_content::CONTENT;
use puffkin_core::{server::Server, world::World};
use puffkin_data::block_properties::{
    Facing, FacingHopper, HopperProperties, HorizontalFacing, PistonProperties,
    RedstoneWallTorchProperties, RepeaterLikeProperties,
};
use puffkin_data::item_stack::ItemStack;
use puffkin_data::{Block, dimension::Dimension, item::Item};
use puffkin_util::math::{position::BlockPos, vector2::Vector2};
use puffkin_world::{chunk::ChunkData, world::BlockFlags};

use crate::test_support::{load_entities, server_with};

const FLOOR: i32 = 64;
/// How much of a tick is left for extra steps.
enum Time {
    /// A sprint has no limit, however slow the machine is.
    Unlimited,
    /// The tick is over before one could start, because of [`SPENT`].
    Over,
}
/// The ticks per second for [`Time::Over`].
const FAST_GAME: f32 = 10000.0;
/// How long ago every tick began, so that it doesn't depend on the machine what fits into one.
const SPENT: Duration = Duration::from_millis(1);

async fn test_server(
    folder: &tempfile::TempDir,
    hide_tick_rate: bool,
    time: Time,
    redstone_rate: i64,
    fast_machines: bool,
) -> (Arc<Server>, Arc<World>) {
    let server = server_with(folder, CONTENT, |config| {
        config.world.redstone = RedstoneConfig {
            mode: RedstoneMode::Optimized,
            hide_tick_rate,
        };
    })
    .await
    .expect("the test server must start");
    match time {
        Time::Unlimited => {
            server.tick_rate_manager.request_game_to_sprint(&server, 1);
        }
        Time::Over => server.tick_rate_manager.set_tick_rate(&server, FAST_GAME),
    }
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    // As if it came from a saved world, because a hidden rule can't be changed.
    server.level_info.rcu(|info| {
        let mut info = (**info).clone();
        info.game_rules.redstone_tick_rate = redstone_rate;
        info.game_rules.fast_pistons_and_hoppers = fast_machines;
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
async fn ticks_through_repeaters(hide_tick_rate: bool, time: Time, redstone_rate: i64) -> u32 {
    const REPEATERS: i32 = 10;
    let folder = tempfile::tempdir().unwrap();
    let (server, world) = test_server(&folder, hide_tick_rate, time, redstone_rate, true).await;
    for x in 1..=REPEATERS {
        set_state(&world, x, FLOOR, 8, repeater(HorizontalFacing::West, 1));
    }
    place(&world, 0, FLOOR, 8, &Block::REDSTONE_BLOCK);
    let last = BlockPos::new(REPEATERS, FLOOR, 8);
    let ticks = ticks_until(&server, || {
        RepeaterLikeProperties::from_state_id(world.get_block_state_id(&last)).powered
    });
    server.shutdown().await;
    ticks
}

fn ticks_until(server: &Arc<Server>, is_done: impl Fn() -> bool) -> u32 {
    let mut ticks = 0;
    while !is_done() {
        assert!(ticks < 200, "it never happened");
        server.tick_worlds_since(Instant::now().checked_sub(SPENT).unwrap());
        ticks += 1;
    }
    ticks
}

/// How many game ticks machines need for: a piston that pushes a block, an item that goes
/// through five hoppers, and a dropper that drops an item.
async fn ticks_of_machines(redstone_rate: i64, fast_machines: bool) -> [u32; 3] {
    let folder = tempfile::tempdir().unwrap();
    let (server, world) = test_server(
        &folder,
        false,
        Time::Unlimited,
        redstone_rate,
        fast_machines,
    )
    .await;

    let mut piston = PistonProperties::default(&Block::PISTON);
    piston.facing = Facing::East;
    set_state(&world, 2, FLOOR, 2, piston.to_state_id(&Block::PISTON));
    place(&world, 3, FLOOR, 2, &Block::STONE);
    place(&world, 1, FLOOR, 2, &Block::REDSTONE_BLOCK);
    let pushed = BlockPos::new(4, FLOOR, 2);
    let push = ticks_until(&server, || world.get_block(&pushed) == &Block::STONE);

    let mut hopper = HopperProperties::default(&Block::HOPPER);
    hopper.facing = FacingHopper::East;
    for x in 2..7 {
        set_state(&world, x, FLOOR, 6, hopper.to_state_id(&Block::HOPPER));
    }
    place(&world, 7, FLOOR, 6, &Block::CHEST);
    let put = |x, z, stack| {
        let block_entity = world.get_block_entity(&BlockPos::new(x, FLOOR, z)).unwrap();
        block_entity.get_inventory().unwrap().set_stack(0, stack);
    };
    let chest = world.get_block_entity(&BlockPos::new(7, FLOOR, 6)).unwrap();
    put(2, 6, ItemStack::new(1, &Item::STONE));
    let hoppers = ticks_until(&server, || {
        !chest.clone().get_inventory().unwrap().is_empty()
    });

    place(&world, 2, FLOOR, 10, &Block::DROPPER);
    put(2, 10, ItemStack::new(1, &Item::STONE));
    let dropper = world
        .get_block_entity(&BlockPos::new(2, FLOOR, 10))
        .unwrap();
    place(&world, 1, FLOOR, 10, &Block::REDSTONE_BLOCK);
    let drop = ticks_until(&server, || {
        dropper.clone().get_inventory().unwrap().is_empty()
    });
    server.shutdown().await;
    [push, hoppers, drop]
}

#[tokio::test]
async fn machines_follow_the_redstone_tick_rate_unless_turned_off() {
    let normal = ticks_of_machines(20, true).await;
    assert_eq!(normal, ticks_of_machines(20, false).await);
    assert_eq!(normal, ticks_of_machines(80, false).await);
    let fast = ticks_of_machines(80, true).await;
    assert_eq!(
        fast,
        normal.map(|ticks| ticks.div_ceil(4)),
        "normal is {normal:?}"
    );
}

#[tokio::test]
async fn repeaters_follow_the_redstone_tick_rate() {
    assert_eq!(
        ticks_through_repeaters(false, Time::Unlimited, 20).await,
        20
    );
    assert_eq!(
        ticks_through_repeaters(false, Time::Unlimited, 40).await,
        10
    );
    assert_eq!(
        ticks_through_repeaters(false, Time::Unlimited, 200).await,
        2
    );
}

#[tokio::test]
async fn a_hidden_redstone_tick_rate_has_no_effect() {
    assert_eq!(
        ticks_through_repeaters(true, Time::Unlimited, 200).await,
        20
    );
}

#[tokio::test]
async fn extra_redstone_steps_never_delay_the_game() {
    assert_eq!(ticks_through_repeaters(false, Time::Over, 200).await, 20);
}

/// A clock that vanilla's torches survive: the torch goes out every 12 ticks, five times in the
/// 60 that count. In game ticks, that is ten times at a rate of 40, and it would burn out.
#[tokio::test]
async fn torches_do_not_burn_out_at_a_higher_rate() {
    let folder = tempfile::tempdir().unwrap();
    let (server, world) = test_server(&folder, false, Time::Unlimited, 40, true).await;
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
