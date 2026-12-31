use std::sync::{Arc, PoisonError};

use crate::test_support::{java_sound_recipient, load_entities, server, wait_for_entities, world};
use puffkin_core::entity::EntityBase;
use puffkin_core::world::World;
use puffkin_data::block_properties::LeverLikeProperties;
use puffkin_data::dimension::Dimension;
use puffkin_data::fluid::Fluid;
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::{Block, BlockDirection};
use puffkin_items::bucket::{dispense_filled_bucket_at, try_place_liquid};
use puffkin_protocol::codec::var_int::VarInt;
use puffkin_protocol::java::server::play::SUseItemOn;
use puffkin_util::math::{position::BlockPos, vector2::Vector2, vector3::Vector3};
use puffkin_util::permission::PermissionLvl;
use puffkin_world::chunk::ChunkData;
use puffkin_world::world::BlockFlags;
use rustc_hash::FxHashSet;

/// The height of the fluids, on a floor of stone.
const Y: i32 = 64;
const SOURCE: BlockPos = BlockPos::new(0, Y, 0);
/// Longer than water needs to flow as far as it can, or lava to flow four blocks.
const TICKS: usize = 160;

fn set(world: &Arc<World>, pos: BlockPos, block: &Block) {
    world.set_block_state(&pos, block.default_state.id, BlockFlags::NOTIFY_ALL);
}

/// Loads a floor of 3 by 3 chunks around the middle of the world, and the chunks next to them.
async fn load_floor(world: &Arc<World>) -> Result<(), Box<dyn std::error::Error>> {
    let mut active = FxHashSet::default();
    for pos in (-2..=2).flat_map(|x| (-2..=2).map(move |z| Vector2::new(x, z))) {
        let chunk = ChunkData::empty_sync(pos.x, pos.y);
        for (x, z) in (0..16).flat_map(|x| (0..16).map(move |z| (x, z))) {
            chunk.set_block_absolute_y(x, Y - 1, z, Block::STONE.default_state.id);
        }
        world.level.insert_loaded_chunk(pos, chunk);
        if pos.x.abs() < 2 && pos.y.abs() < 2 {
            load_entities(world, pos);
            wait_for_entities(world, pos).await?;
            active.insert(pos);
        }
    }
    *world.active_chunks.write().map_err(|_| "active chunks")? = Arc::new(active);
    Ok(())
}

fn run(world: &Arc<World>) {
    for _ in 0..TICKS {
        world.tick_environment();
        world.tick_chunks();
    }
}

fn change_border(world: &World, diameter: f64, holds_fluids: bool) {
    let mut border = (world.worldborder.lock()).unwrap_or_else(PoisonError::into_inner);
    border.set_diameter(world, diameter, None);
    border.set_holds_fluids(holds_fluids);
}

/// The lowest and the highest x and z with a fluid at a height.
fn reach(world: &World, y: i32) -> Option<[i32; 4]> {
    let mut reach: Option<[i32; 4]> = None;
    for (x, z) in (-16..32).flat_map(|x| (-16..32).map(move |z| (x, z))) {
        if world.get_fluid(&BlockPos::new(x, y, z)) != &Fluid::EMPTY {
            let [min_x, max_x, min_z, max_z] = reach.unwrap_or([x, x, z, z]);
            reach = Some([min_x.min(x), max_x.max(x), min_z.min(z), max_z.max(z)]);
        }
    }
    reach
}

#[tokio::test]
async fn fluids_stay_in_a_border_that_holds_them() -> Result<(), Box<dyn std::error::Error>> {
    for fluid in [&Block::WATER, &Block::LAVA] {
        let folder = tempfile::tempdir()?;
        let world = world(&folder);
        load_floor(&world).await?;
        // The blocks from -2 to 1 are inside. A hole outside would pull everything there.
        change_border(&world, 4.0, true);
        let hole = BlockPos::new(3, Y - 1, 0);
        set(&world, hole, &Block::AIR);
        set(&world, hole.down(), &Block::STONE);
        run(&world);
        set(&world, SOURCE, fluid);
        run(&world);
        assert_eq!(reach(&world, Y), Some([-2, 1, -2, 1]), "{}", fluid.name);
        assert_eq!(reach(&world, Y - 1), None);

        change_border(&world, 6.0, true);
        run(&world);
        assert_eq!(reach(&world, Y), Some([-3, 2, -3, 2]), "{}", fluid.name);

        // Without the setting the hole gets it, as in vanilla.
        change_border(&world, 6.0, false);
        run(&world);
        assert_eq!(world.get_block(&hole), fluid);

        change_border(&world, 4.0, true);
        run(&world);
        assert_eq!(reach(&world, Y), Some([-2, 1, -2, 1]), "{}", fluid.name);
        assert_eq!(reach(&world, Y - 1), None);
        world.level.shutdown().await;
    }
    Ok(())
}

#[tokio::test]
async fn held_water_flows_on_after_a_reload() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    load_floor(&world).await?;
    let source = BlockPos::new(8, Y, 8);
    (world.worldborder.lock().map_err(|_| "border")?).set_center(&world, 8.0, 8.0);
    change_border(&world, 4.0, true);
    run(&world);
    set(&world, source, &Block::WATER);
    run(&world);
    assert_eq!(reach(&world, Y), Some([6, 9, 6, 9]));

    let pos = source.chunk_position();
    let (_, unloaded) = (world.level.loaded_chunks.remove(&pos)).ok_or("missing chunk")?;
    change_border(&world, 6.0, true);
    run(&world);
    let saved = unloaded.internal_to_bytes()?;
    let loaded = Arc::new(ChunkData::internal_from_bytes(&saved, pos)?);
    world.level.insert_loaded_chunk(pos, loaded);
    world.post_process_chunks(&[pos]);
    run(&world);
    assert_eq!(reach(&world, Y), Some([5, 10, 5, 10]));
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn borders_leave_fluids_outside_alone() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    load_floor(&world).await?;
    change_border(&world, 4.0, true);
    run(&world);
    // A lake outside flows over the edge
    let lake = BlockPos::new(4, Y, 0);
    set(&world, lake, &Block::WATER);
    run(&world);
    assert_eq!(world.get_block(&lake), &Block::WATER);
    assert_eq!(world.get_block(&BlockPos::new(1, Y, 0)), &Block::WATER);
    assert_eq!(world.get_block(&BlockPos::new(9, Y, 0)), &Block::WATER);
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn buckets_do_not_get_fluids_over_the_border() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    load_floor(&world).await?;
    let edge = BlockPos::new(1, Y, 0);
    for (holds_fluids, x) in [(true, None), (false, Some(2))] {
        change_border(&world, 4.0, holds_fluids);
        world.tick_environment();
        for item in [&Item::WATER_BUCKET, &Item::LAVA_BUCKET] {
            let placed = try_place_liquid(&world, item, edge, BlockDirection::East, false, None);
            assert_eq!(placed.map(|pos| pos.0.x), x);
            set(&world, edge.east(), &Block::AIR);
            let bucket = ItemStack::new(1, item);
            let dispensed = dispense_filled_bucket_at(&world, edge, BlockDirection::East, &bucket);
            assert_eq!(dispensed, !holds_fluids);
            set(&world, edge.east(), &Block::AIR);
        }
    }
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn players_can_not_change_blocks_outside() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    load_floor(&world).await?;
    change_border(&world, 4.0, false);
    let (player, _peer) = java_sound_recipient(&server, &world, "BorderTest")?;
    player.set_client_loaded(true);
    player.permission_lvl.store(PermissionLvl::Four);
    player.teleport(Vector3::new(0.5, 64.0, 0.5), None, None, player.world());
    let client = player.client.java().ok_or("missing Java client")?;
    for (x, is_inside) in [(1, true), (2, false)] {
        let pos = BlockPos::new(x, Y, 0);
        set(&world, pos, &Block::LEVER);
        let click = SUseItemOn {
            hand: VarInt(0),
            position: pos,
            face: VarInt(BlockDirection::Up.to_index().into()),
            cursor_pos: Vector3::new(0.5, 0.5, 0.5),
            inside_block: false,
            is_against_world_border: false,
            sequence: VarInt(1),
        };
        client.handle_use_item_on(&player, &click, &server)?;
        let lever = LeverLikeProperties::from_state_id(world.get_block_state_id(&pos));
        assert_eq!(lever.powered, is_inside);
        assert_eq!(player.break_block(&world, &pos), is_inside);
        assert_eq!(world.get_block_state(&pos).is_air(), is_inside);
    }
    world.level.shutdown().await;
    Ok(())
}
