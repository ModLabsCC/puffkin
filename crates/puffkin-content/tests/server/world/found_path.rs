use std::sync::Arc;

use puffkin_core::{
    entity::ai::pathfinder::found_path::{FoundPath, Walker},
    world::World,
};
use puffkin_data::Block;
use puffkin_util::math::{position::BlockPos, vector2::Vector2, vector3::Vector3};
use puffkin_world::{chunk::ChunkData, world::BlockFlags};

use crate::test_support::world;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const PLAYER: Walker = Walker {
    width: 0.6,
    height: 1.8,
    max_fall: 3.0,
    opens_doors: true,
    swims: true,
};
const MOST: usize = 20_000;

/// Loads 3 by 3 chunks with a floor at y 64, from -16 to 31.
fn load_floor(world: &Arc<World>) {
    for (x, z) in (-1..=1).flat_map(|x| (-1..=1).map(move |z| (x, z))) {
        let chunk = ChunkData::empty_sync(x, z);
        for (x, z) in (0..16).flat_map(|x| (0..16).map(move |z| (x, z))) {
            chunk.set_block_absolute_y(x, 63, z, Block::STONE.default_state.id);
        }
        world.level.insert_loaded_chunk(Vector2::new(x, z), chunk);
    }
}

fn put(world: &Arc<World>, x: std::ops::RangeInclusive<i32>, y: i32, z: i32, block: &Block) {
    for x in x {
        let place = BlockPos::new(x, y, z);
        let flags = BlockFlags::SKIP_DROPS | BlockFlags::FORCE_STATE;
        world.set_block_state(&place, block.default_state.id, flags);
    }
}

fn find(world: &Arc<World>, to: (f64, f64, f64), walker: &Walker) -> Option<FoundPath> {
    FoundPath::find(world, START, to.into(), walker, 0, MOST)
}

const START: Vector3<f64> = Vector3::new(4.5, 64.0, 0.5);

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn paths_go_straight_and_around_what_is_in_the_way() -> TestResult {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    load_floor(&world);

    // Nothing is in the way, and mobs would only turn by 45 degrees.
    let open = find(&world, (23.5, 64.0, 7.5), &PLAYER).ok_or("no path")?;
    assert!(open.arrives);
    assert_eq!(open.places, [Vector3::new(23.5, 64.0, 7.5)]);
    assert!((open.length(START) - 19f64.hypot(7.0)).abs() < 1e-6);
    // Somebody in the air begins on the ground below.
    let above = Vector3::new(4.5, 70.3, 0.5);
    let fallen = FoundPath::find(&world, above, (23.5, 64.0, 7.5).into(), &PLAYER, 0, MOST);
    assert_eq!(fallen.ok_or("no path")?.places, open.places);

    // A wall with a gap at its end.
    for y in 64..67 {
        put(&world, -16..=20, y, 4, &Block::STONE);
    }
    let around = find(&world, (4.5, 64.0, 8.5), &PLAYER).ok_or("no path")?;
    assert!(around.arrives);
    assert_eq!(around.places.last(), Some(&Vector3::new(4.5, 64.0, 8.5)));
    assert!(
        around.places.iter().any(|place| place.x > 21.0),
        "{around:?}"
    );
    let length = around.length(START);
    assert!((34.0..38.0).contains(&length), "{length}");

    // A door in it is shorter, for whoever can open it.
    put(&world, 4..=4, 65, 4, &Block::AIR);
    put(&world, 4..=4, 64, 4, &Block::OAK_DOOR);
    let through = find(&world, (4.5, 64.0, 8.5), &PLAYER).ok_or("no path")?;
    assert!(
        through.arrives && through.length(START) < 9.0,
        "{through:?}"
    );
    let shut_out = Walker {
        opens_doors: false,
        ..PLAYER
    };
    let shut_out = find(&world, (4.5, 64.0, 8.5), &shut_out).ok_or("no path")?;
    assert!((shut_out.length(START) - length).abs() < 1e-6);

    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn paths_climb_swim_and_end_as_close_as_they_can() -> TestResult {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    load_floor(&world);

    // Two steps up to a platform, and the second one is a slab.
    for z in -16..=31 {
        put(&world, 10..=31, 64, z, &Block::STONE);
        put(&world, 12..=31, 65, z, &Block::SMOOTH_STONE_SLAB);
    }
    let up = find(&world, (16.5, 65.5, 0.5), &PLAYER).ok_or("no path")?;
    assert!(up.arrives);
    let heights: Vec<f64> = up.places.iter().map(|place| place.y).collect();
    assert_eq!(heights, [64.0, 65.0, 65.0, 65.5, 65.5]);

    // A river, and then nothing at all.
    for z in -16..=31 {
        put(&world, 0..=1, 63, z, &Block::WATER);
        put(&world, -8..=-6, 63, z, &Block::AIR);
    }
    let across = (-3.5, 64.0, 0.5);
    assert!(find(&world, across, &PLAYER).ok_or("no path")?.arrives);
    let dry = Walker {
        swims: false,
        ..PLAYER
    };
    let dry = find(&world, across, &dry).ok_or("no path")?;
    assert!(!dry.arrives);
    assert_eq!(dry.places.last(), Some(&Vector3::new(2.5, 64.0, 0.5)));
    let end = find(&world, (-12.5, 64.0, 0.5), &PLAYER).ok_or("no path")?;
    assert!(!end.arrives);
    assert_eq!(end.places.last(), Some(&Vector3::new(-4.5, 64.0, 0.5)));
    // There is no ground to begin on.
    let nowhere = FoundPath::find(&world, (-6.5, 64.0, 0.5).into(), START, &PLAYER, 0, MOST);
    assert!(nowhere.is_none());

    Ok(())
}
