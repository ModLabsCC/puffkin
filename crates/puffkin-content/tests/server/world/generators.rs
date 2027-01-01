use std::{sync::Arc, time::Instant};

use puffkin_core::{
    plugin::{
        BoxFuture, EventRwHandler,
        api::events::{EventPriority, block::generator_delay::GeneratorDelayEvent},
    },
    server::Server,
    world::World,
};
use puffkin_data::{
    Block,
    block_properties::{Facing, PistonProperties},
    dimension::Dimension,
};
use puffkin_util::math::{position::BlockPos, vector2::Vector2};
use puffkin_world::{chunk::ChunkData, world::BlockFlags};
use rustc_hash::FxHashSet;

use crate::test_support::{server, wait_for_entities, world};

/// Where the blocks form.
const POS: BlockPos = BlockPos::new(8, 64, 8);
/// How long lava takes for one block.
const LAVA_DELAY: usize = 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Cobblestone,
    Stone,
    Basalt,
}

fn set(world: &Arc<World>, pos: BlockPos, block: &Block) {
    world.set_block_state(&pos, block.default_state.id, BlockFlags::NOTIFY_ALL);
}

impl Kind {
    const fn block(self) -> &'static Block {
        match self {
            Self::Cobblestone => &Block::COBBLESTONE,
            Self::Stone => &Block::STONE,
            Self::Basalt => &Block::BASALT,
        }
    }

    /// Builds the generator into solid ground, so that nothing flows anywhere else.
    fn build(self, world: &Arc<World>, pos: BlockPos) {
        set(world, pos, &Block::AIR);
        match self {
            Self::Cobblestone => {
                // The water falls into a hole next to the place, so it never flows in.
                set(world, pos.east().down(), &Block::AIR);
                set(world, pos.east(), &Block::AIR);
                set(world, pos.east().east(), &Block::WATER);
                set(world, pos.west(), &Block::LAVA);
            }
            Self::Stone => {
                set(world, pos.east(), &Block::WATER);
                set(world, pos.up(), &Block::LAVA);
            }
            Self::Basalt => {
                set(world, pos.down(), &Block::SOUL_SOIL);
                set(world, pos.east(), &Block::BLUE_ICE);
                set(world, pos.west(), &Block::LAVA);
            }
        }
    }
}

/// Loads 3 by 3 chunks of bedrock up to above the generators.
async fn load_ground(world: &Arc<World>) -> Result<(), Box<dyn std::error::Error>> {
    let mut active = FxHashSet::default();
    for pos in (-1..=1).flat_map(|x| (-1..=1).map(move |z| Vector2::new(x, z))) {
        let chunk = ChunkData::empty_sync(pos.x, pos.y);
        for (x, z) in (0..16).flat_map(|x| (0..16).map(move |z| (x, z))) {
            for y in POS.0.y - 2..=POS.0.y + 2 {
                chunk.set_block_absolute_y(x, y, z, Block::BEDROCK.default_state.id);
            }
        }
        world.level.insert_loaded_chunk(pos, chunk);
        crate::test_support::load_entities(world, pos);
        wait_for_entities(world, pos).await?;
        active.insert(pos);
    }
    *world.active_chunks.write().map_err(|_| "active chunks")? = Arc::new(active);
    Ok(())
}

fn tick(world: &Arc<World>) {
    world.tick_environment();
    world.tick_chunks();
}

/// Ticks until the block is there.
fn wait_for(world: &Arc<World>, pos: BlockPos, block: &Block) -> usize {
    (1..=500)
        .find(|_| {
            tick(world);
            world.get_block(&pos) == block
        })
        .unwrap_or_else(|| panic!("no {} after 500 ticks", block.name))
}

/// Breaks each block as soon as it is there, and returns how long the next ones took.
fn mine(world: &Arc<World>, kind: Kind) -> [usize; 5] {
    [(); 5].map(|()| {
        set(world, POS, &Block::AIR);
        wait_for(world, POS, kind.block())
    })
}

#[tokio::test]
async fn generators_are_as_fast_as_the_setting() -> Result<(), Box<dyn std::error::Error>> {
    for kind in [Kind::Cobblestone, Kind::Stone, Kind::Basalt] {
        let folder = tempfile::tempdir()?;
        let world = world(&folder);
        load_ground(&world).await?;
        kind.build(&world, POS);
        wait_for(&world, POS, kind.block());
        assert_eq!(mine(&world, kind), [LAVA_DELAY; 5], "{kind:?}");

        world.set_generator_ticks(Some(20));
        // The setting counts from the next block on.
        assert_eq!(mine(&world, kind), [LAVA_DELAY, 20, 20, 20, 20], "{kind:?}");
        // The water of the stone generator needs 5 ticks to flow back.
        let fastest = if kind == Kind::Stone { 5 } else { 2 };
        world.set_generator_ticks(Some(2));
        let fast = [20, fastest, fastest, fastest, fastest];
        assert_eq!(mine(&world, kind), fast, "{kind:?}");
        world.set_generator_ticks(Some(50));
        assert_eq!(mine(&world, kind), [fastest, 50, 50, 50, 50], "{kind:?}");
        world.level.shutdown().await;
    }
    Ok(())
}

#[tokio::test]
async fn slow_miners_get_the_next_block_at_once() -> Result<(), Box<dyn std::error::Error>> {
    for (kind, expected) in [(Kind::Cobblestone, 1), (Kind::Stone, 5), (Kind::Basalt, 1)] {
        let folder = tempfile::tempdir()?;
        let world = world(&folder);
        load_ground(&world).await?;
        world.set_generator_ticks(Some(40));
        kind.build(&world, POS);
        wait_for(&world, POS, kind.block());
        for waited in [39, 40, 100] {
            (0..waited).for_each(|_| tick(&world));
            set(&world, POS, &Block::AIR);
            assert_eq!(wait_for(&world, POS, kind.block()), expected, "{kind:?}");
        }
        world.level.shutdown().await;
    }
    Ok(())
}

#[tokio::test]
async fn nothing_forms_without_lava_and_water() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    load_ground(&world).await?;
    let run = || (0..60).for_each(|_| tick(&world));
    world.set_generator_ticks(Some(10));
    Kind::Cobblestone.build(&world, POS);
    wait_for(&world, POS, &Block::COBBLESTONE);

    // Somebody puts a block there
    set(&world, POS, &Block::AIR);
    set(&world, POS, &Block::GLASS);
    run();
    assert_eq!(world.get_block(&POS), &Block::GLASS);

    set(&world, POS.west(), &Block::AIR);
    set(&world, POS, &Block::AIR);
    run();
    assert_eq!(world.get_block(&POS), &Block::AIR);

    set(&world, POS.west(), &Block::LAVA);
    wait_for(&world, POS, &Block::COBBLESTONE);
    set(&world, POS.east().east(), &Block::AIR);
    run();
    set(&world, POS, &Block::AIR);
    run();
    assert_eq!(world.get_block(&POS), &Block::LAVA);
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn lava_is_as_slow_as_before_everywhere_else() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    load_ground(&world).await?;
    world.set_generator_ticks(Some(1));
    Kind::Basalt.build(&world, POS);
    wait_for(&world, POS, &Block::BASALT);
    // Another way for the same lava
    let way = [1, 2, 3].map(|blocks| POS.west().add(0, 0, blocks));
    (0..2 * LAVA_DELAY).for_each(|_| tick(&world));
    for pos in way {
        set(&world, pos, &Block::AIR);
    }
    let mut reached = [0; 3];
    for now in 1..=100 {
        set(&world, POS, &Block::AIR);
        tick(&world);
        assert_eq!(world.get_block(&POS), &Block::BASALT, "tick {now}");
        for (pos, reached) in way.iter().zip(&mut reached) {
            if *reached == 0 && world.get_block(pos) == &Block::LAVA {
                *reached = now;
            }
        }
    }
    assert_eq!(reached, [1, 2, 3].map(|blocks| blocks * LAVA_DELAY));
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn generators_go_on_after_a_reload() -> Result<(), Box<dyn std::error::Error>> {
    for kind in [Kind::Cobblestone, Kind::Stone, Kind::Basalt] {
        let folder = tempfile::tempdir()?;
        let world = world(&folder);
        load_ground(&world).await?;
        world.set_generator_ticks(Some(100));
        kind.build(&world, POS);
        wait_for(&world, POS, kind.block());
        set(&world, POS, &Block::AIR);
        // By now the lava has tried to flow on its own, and was held back.
        (0..70).for_each(|_| tick(&world));
        assert_ne!(world.get_block(&POS), kind.block());

        let pos = POS.chunk_position();
        let (_, unloaded) = (world.level.loaded_chunks.remove(&pos)).ok_or("missing chunk")?;
        (0..50).for_each(|_| tick(&world));
        let saved = unloaded.internal_to_bytes()?;
        let loaded = Arc::new(ChunkData::internal_from_bytes(&saved, pos)?);
        world.level.insert_loaded_chunk(pos, loaded);
        world.level.track_scheduled_chunk(pos);
        assert!(
            wait_for(&world, POS, kind.block()) <= LAVA_DELAY,
            "{kind:?}"
        );
        world.level.shutdown().await;
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pistons_empty_a_generator() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    load_ground(&world).await?;
    world.set_generator_ticks(Some(50));
    Kind::Cobblestone.build(&world, POS);
    wait_for(&world, POS, &Block::COBBLESTONE);

    let mut piston = PistonProperties::default(&Block::PISTON);
    piston.facing = Facing::South;
    let pushed = POS.south();
    set(&world, pushed, &Block::AIR);
    let piston_pos = POS.north();
    let state_id = piston.to_state_id(&Block::PISTON);
    world.set_block_state(&piston_pos, state_id, BlockFlags::NOTIFY_ALL);
    let formed = world.level.game_time() - 1;
    set(&world, piston_pos.north(), &Block::REDSTONE_BLOCK);
    for chunk in world
        .active_chunks
        .read()
        .map_err(|_| "active chunks")?
        .iter()
    {
        (world.forced_chunks.lock().map_err(|_| "forced chunks")?).insert(*chunk);
    }
    let tick = || server.tick_worlds_since(Instant::now());
    (0..10).for_each(|_| tick());
    assert_eq!(world.get_block(&pushed), &Block::COBBLESTONE);
    set(&world, piston_pos.north(), &Block::BEDROCK);
    (0..10).for_each(|_| tick());
    assert!(world.get_block_state(&POS).is_air());
    let pulled = world.level.game_time();
    let ticks = wait_for(&world, POS, &Block::COBBLESTONE);
    assert!(pulled + i64::try_from(ticks)? - formed <= 51);
    world.level.shutdown().await;
    Ok(())
}

/// Makes the generators in the south slow.
struct Islands;

impl EventRwHandler<GeneratorDelayEvent> for Islands {
    fn handle<'a>(
        &'a self,
        _server: &'a Arc<Server>,
        event: &'a mut GeneratorDelayEvent,
    ) -> BoxFuture<'a, ()> {
        assert_eq!(event.ticks, 0);
        event.ticks = if event.block_pos.0.z > POS.0.z {
            45
        } else {
            15
        };
        Box::pin(async {})
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugins_choose_the_speed_of_each_place() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    load_ground(&world).await?;
    (server.plugin_manager).register_blocking(Arc::new(Islands), EventPriority::Normal, None);
    let places = [POS, POS.add(0, 0, 4)];
    for pos in places {
        Kind::Cobblestone.build(&world, pos);
    }
    for pos in places {
        wait_for(&world, pos, &Block::COBBLESTONE);
    }
    (0..50).for_each(|_| tick(&world));
    let mut blocks = [0; 2];
    for _ in 0..91 {
        for pos in places {
            set(&world, pos, &Block::AIR);
        }
        tick(&world);
        for (pos, blocks) in places.iter().zip(&mut blocks) {
            *blocks += usize::from(world.get_block(pos) == &Block::COBBLESTONE);
        }
    }
    assert_eq!(blocks, [7, 3]);
    world.level.shutdown().await;
    Ok(())
}
