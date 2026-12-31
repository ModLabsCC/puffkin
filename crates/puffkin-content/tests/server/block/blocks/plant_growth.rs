use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
};

use puffkin_core::{
    block::RandomTickArgs,
    plugin::{
        BoxFuture, EventRwHandler,
        api::events::{
            EventPriority,
            block::{block_grow::BlockGrowEvent, block_spread::BlockSpreadEvent},
        },
    },
    server::Server,
    world::{MAX_LIGHT_LEVEL, World},
};
use puffkin_data::{
    Block, BlockStateId,
    block_properties::{BambooLeaves, Property},
    dimension::Dimension,
};
use puffkin_util::math::{position::BlockPos, vector2::Vector2};
use puffkin_world::chunk::{ChunkData, format::LightContainer};

use crate::test_support;

const PLANT: BlockPos = BlockPos::new(8, 64, 8);
/// The rarest growth has a chance of less than one percent for each random tick.
const ATTEMPTS: usize = 20_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Grow,
    Spread,
}

/// Notes the events, and cancels them if it's told to.
#[derive(Default)]
struct Gardener {
    cancels: AtomicBool,
    events: Mutex<Vec<(Kind, BlockPos, BlockStateId)>>,
}

impl EventRwHandler<BlockGrowEvent> for Gardener {
    fn handle<'a>(
        &'a self,
        _server: &'a Arc<Server>,
        event: &'a mut BlockGrowEvent,
    ) -> BoxFuture<'a, ()> {
        let grown = (Kind::Grow, event.block_pos, event.new_state_id);
        self.events.lock().unwrap().push(grown);
        event.cancelled = self.cancels.load(Relaxed);
        Box::pin(async {})
    }
}

impl EventRwHandler<BlockSpreadEvent> for Gardener {
    fn handle<'a>(
        &'a self,
        _server: &'a Arc<Server>,
        event: &'a mut BlockSpreadEvent,
    ) -> BoxFuture<'a, ()> {
        let grown = (Kind::Spread, event.target_pos, event.new_state_id);
        self.events.lock().unwrap().push(grown);
        event.cancelled = self.cancels.load(Relaxed);
        Box::pin(async {})
    }
}

/// The blocks around a plant, by their distance to it. All others are air.
type Bed = HashMap<(i32, i32, i32), BlockStateId>;

fn state(block: &Block, properties: &[Property]) -> BlockStateId {
    block.from_properties(properties).to_state_id(block)
}

/// `plant` on a floor of `floor`.
fn on(floor: &Block, plant: BlockStateId) -> Bed {
    let mut bed: Bed = (-4..=4)
        .flat_map(|x| (-4..=4).map(move |z| ((x, -1, z), floor.default_state.id)))
        .collect();
    bed.insert((0, 0, 0), plant);
    bed
}

/// `plant` with `support` on the side of it.
fn at(support: &Block, side: (i32, i32, i32), plant: BlockStateId) -> Bed {
    Bed::from([(side, support.default_state.id), ((0, 0, 0), plant)])
}

#[expect(clippy::too_many_lines, reason = "a few lines for each plant")]
fn beds() -> Vec<(&'static str, Kind, Bed)> {
    use Kind::{Grow, Spread};
    use Property::{Age, Hanging, Leaves};

    let aged = |block: &Block, age| state(block, &[Age(age)]);
    let pitcher = |age| aged(&Block::PITCHER_CROP, age);
    let bamboo = |leaves| state(&Block::BAMBOO, &[Leaves(leaves)]);
    let mut stalk = on(&Block::DIRT, bamboo(BambooLeaves::Small));
    for (y, leaves) in [(-2, BambooLeaves::None), (-1, BambooLeaves::Small)] {
        stalk.insert((0, y, 0), bamboo(leaves));
    }
    let mut kelp = on(&Block::STONE, aged(&Block::KELP, 3));
    kelp.insert((0, 1, 0), Block::WATER.default_state.id);
    let propagule = [Hanging(true), Age(1)];
    let north = (0, 0, -1);
    let (above, below) = ((0, 1, 0), (0, -1, 0));
    let mut grass = on(&Block::DIRT, Block::AIR.default_state.id);
    grass.insert((0, 0, 0), Block::GRASS_BLOCK.default_state.id);
    let mut mycelium = grass.clone();
    mycelium.insert((0, 0, 0), Block::MYCELIUM.default_state.id);

    let mut vines = at(
        &Block::STONE,
        north,
        state(&Block::VINE, &[Property::North(true)]),
    );
    let spreading_vines = vines.clone();
    vines.insert((1, 0, 0), Block::STONE.default_state.id);

    vec![
        ("wheat", Grow, on(&Block::FARMLAND, aged(&Block::WHEAT, 3))),
        (
            "beetroots",
            Grow,
            on(&Block::FARMLAND, aged(&Block::BEETROOTS, 1)),
        ),
        (
            "torchflower",
            Grow,
            on(&Block::FARMLAND, aged(&Block::TORCHFLOWER_CROP, 1)),
        ),
        ("pitcher", Grow, on(&Block::FARMLAND, pitcher(0))),
        ("high pitcher", Grow, on(&Block::FARMLAND, pitcher(2))),
        (
            "stem",
            Grow,
            on(&Block::FARMLAND, aged(&Block::MELON_STEM, 2)),
        ),
        (
            "fruit",
            Grow,
            on(&Block::FARMLAND, aged(&Block::PUMPKIN_STEM, 7)),
        ),
        (
            "nether wart",
            Grow,
            on(&Block::SOUL_SAND, aged(&Block::NETHER_WART, 0)),
        ),
        (
            "berries",
            Grow,
            on(&Block::GRASS_BLOCK, aged(&Block::SWEET_BERRY_BUSH, 1)),
        ),
        (
            "cocoa",
            Grow,
            at(&Block::JUNGLE_LOG, north, aged(&Block::COCOA, 0)),
        ),
        (
            "propagule",
            Grow,
            at(
                &Block::MANGROVE_LEAVES,
                above,
                state(&Block::MANGROVE_PROPAGULE, &propagule),
            ),
        ),
        (
            "bamboo shoot",
            Grow,
            on(&Block::DIRT, Block::BAMBOO_SAPLING.default_state.id),
        ),
        ("bamboo", Grow, stalk),
        ("cactus", Grow, on(&Block::SAND, aged(&Block::CACTUS, 15))),
        (
            "cactus flower",
            Grow,
            on(&Block::SAND, aged(&Block::CACTUS, 8)),
        ),
        (
            "sugar cane",
            Grow,
            on(&Block::SAND, aged(&Block::SUGAR_CANE, 15)),
        ),
        ("kelp", Grow, kelp),
        (
            "cave vines",
            Grow,
            at(&Block::STONE, above, aged(&Block::CAVE_VINES, 3)),
        ),
        (
            "weeping vines",
            Grow,
            at(&Block::NETHERRACK, above, aged(&Block::WEEPING_VINES, 3)),
        ),
        (
            "twisting vines",
            Grow,
            at(&Block::NETHERRACK, below, aged(&Block::TWISTING_VINES, 3)),
        ),
        (
            "chorus",
            Grow,
            at(&Block::END_STONE, below, aged(&Block::CHORUS_FLOWER, 0)),
        ),
        // It can't get higher on stone, so it gets branches or stops growing.
        (
            "chorus branch",
            Grow,
            at(&Block::STONE, below, aged(&Block::CHORUS_FLOWER, 0)),
        ),
        (
            "old chorus",
            Grow,
            at(&Block::STONE, below, aged(&Block::CHORUS_FLOWER, 4)),
        ),
        (
            "mushroom",
            Spread,
            on(&Block::MYCELIUM, Block::RED_MUSHROOM.default_state.id),
        ),
        ("vines", Grow, vines),
        ("spreading vines", Spread, spreading_vines),
        ("grass", Spread, grass),
        ("mycelium", Spread, mycelium),
    ]
}

/// Every block near [`PLANT`].
fn surroundings() -> impl Iterator<Item = (i32, i32, i32)> {
    (-5..=5).flat_map(|x| (-5..=5).flat_map(move |y| (-5..=5).map(move |z| (x, y, z))))
}

fn plant(world: &World, bed: &Bed) {
    for place in surroundings() {
        let state_id = bed.get(&place).copied().unwrap_or(BlockStateId::AIR);
        let pos = PLANT.add(place.0, place.1, place.2);
        world.level.set_block_state(&pos, state_id);
    }
}

fn is_planted(world: &World, bed: &Bed) -> bool {
    surroundings().all(|place| {
        let state_id = bed.get(&place).copied().unwrap_or(BlockStateId::AIR);
        world.get_block_state_id(&PLANT.add(place.0, place.1, place.2)) == state_id
    })
}

/// Ticks the plant of `bed` until it grows in this way, and returns the events of that.
fn grow(
    world: &Arc<World>,
    gardener: &Gardener,
    kind: Kind,
    bed: &Bed,
) -> Vec<(Kind, BlockPos, BlockStateId)> {
    for _ in 0..ATTEMPTS {
        plant(world, bed);
        let (block, state_id) = world.get_block_and_state_id(&PLANT);
        let behaviour = world.block_registry.get_puffkin_block(block.id).unwrap();
        behaviour.random_tick(RandomTickArgs {
            world,
            block,
            state_id,
            position: &PLANT,
        });
        let events = std::mem::take(&mut *gardener.events.lock().unwrap());
        if events.iter().any(|event| event.0 == kind) {
            return events;
        }
    }
    Vec::new()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugins_decide_what_grows() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    for x in -1..=1 {
        for z in -1..=1 {
            let chunk = ChunkData::empty_sync(x, z);
            chunk.light_engine.lock().unwrap().block_light =
                vec![LightContainer::Empty(MAX_LIGHT_LEVEL); chunk.section.count].into();
            world.level.insert_loaded_chunk(Vector2::new(x, z), chunk);
        }
    }
    let gardener = Arc::new(Gardener::default());
    let plugins = &server.plugin_manager;
    plugins.register_blocking::<BlockGrowEvent, _>(gardener.clone(), EventPriority::Normal, None);
    plugins.register_blocking::<BlockSpreadEvent, _>(gardener.clone(), EventPriority::Normal, None);

    for (name, kind, bed) in beds() {
        gardener.cancels.store(true, Relaxed);
        let refused = grow(&world, &gardener, kind, &bed);
        assert!(!refused.is_empty(), "{name} has no event");
        assert!(is_planted(&world, &bed), "{name} grew: {refused:?}");

        gardener.cancels.store(false, Relaxed);
        let grown = grow(&world, &gardener, kind, &bed);
        assert!(!is_planted(&world, &bed), "{name} did not grow");
        for (_, pos, state_id) in grown {
            assert_eq!(world.get_block_state_id(&pos), state_id, "{name}");
        }
    }

    // Bone meal has an event of its own.
    gardener.cancels.store(true, Relaxed);
    for (name, block, floor) in [
        ("wheat", &Block::WHEAT, &Block::FARMLAND),
        ("pitcher", &Block::PITCHER_CROP, &Block::FARMLAND),
        ("bamboo", &Block::BAMBOO, &Block::DIRT),
        ("kelp", &Block::KELP, &Block::STONE),
    ] {
        let mut bed = on(floor, block.default_state.id);
        if block == &Block::KELP {
            bed.insert((0, 1, 0), Block::WATER.default_state.id);
        }
        plant(&world, &bed);
        let state_id = world.get_block_state_id(&PLANT);
        (world.block_registry).bone_meal(block, &world, &PLANT, state_id);
        assert!(!is_planted(&world, &bed), "{name}");
        assert!(gardener.events.lock().unwrap().is_empty(), "{name}");
    }
    server.shutdown().await;
    Ok(())
}
