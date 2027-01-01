use std::sync::{Arc, atomic::Ordering};

use puffkin_core::{
    entity::{
        Entity, EntityBase,
        ai::pathfinder::{GroundPathNavigation, PathNavigationTrait, path::Path},
        decoration::armor_stand::ArmorStandEntity,
        item::ItemEntity,
        living::LivingEntity,
        projectile::arrow::ArrowEntity,
    },
    world::World,
};
use puffkin_data::{
    Block, dimension::Dimension, entity::EntityType, item::Item, item_stack::ItemStack,
};
use puffkin_util::math::{
    boundingbox::BoundingBox, position::BlockPos, vector2::Vector2, vector3::Vector3,
};
use puffkin_world::{chunk::ChunkData, world::BlockFlags};

use crate::test_support::{server, wait_for_entities, world};

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// Loads 3 by 3 chunks with a floor at y 64, except for the columns in `gap`.
async fn load_floor(world: &Arc<World>, gap: std::ops::Range<i32>) -> TestResult {
    let chunks = (-1..=1).flat_map(|x| (-1..=1).map(move |z| Vector2::new(x, z)));
    for pos in chunks.clone() {
        let chunk = ChunkData::empty_sync(pos.x, pos.y);
        for (x, z) in (0..16).flat_map(|x| (0..16).map(move |z| (x, z))) {
            if !gap.contains(&(pos.x * 16 + x as i32)) {
                chunk.set_block_absolute_y(x, 63, z, Block::BEDROCK.default_state.id);
            }
        }
        world.level.insert_loaded_chunk(pos, chunk);
        crate::test_support::load_entities(world, pos);
        wait_for_entities(world, pos).await?;
    }
    *world.active_chunks.write().map_err(|_| "active chunks")? = Arc::new(chunks.collect());
    Ok(())
}

fn sized(low: (f64, f64, f64), high: (f64, f64, f64)) -> BoundingBox {
    BoundingBox::new(low.into(), high.into())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn things_lie_on_boxes_until_they_are_gone() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    load_floor(&world, 0..0).await?;
    let boxes = world.add_solid_boxes(
        Vector3::new(8.3, 70.2, 8.7),
        vec![sized((-0.55, 0.0, -0.55), (0.55, 1.1, 0.55))],
    )?;

    let above = Vector3::new(8.3, 73.0, 8.7);
    let stand = Arc::new(ArmorStandEntity::new(Entity::new(
        world.clone(),
        above,
        &EntityType::ARMOR_STAND,
    )));
    let item = Arc::new(ItemEntity::new_with_velocity(
        Entity::new(world.clone(), above, &EntityType::ITEM),
        ItemStack::new(1, &Item::STONE),
        Vector3::new(0.0, 0.0, 0.0),
        40,
    ));
    let arrow = Arc::new(ArrowEntity::new(
        Entity::new(
            world.clone(),
            Vector3::new(4.5, 70.9, 8.7),
            &EntityType::ARROW,
        ),
        None,
    ));
    arrow.entity.velocity.store(Vector3::new(2.0, 0.0, 0.0));
    world.spawn_entity(stand.clone());
    world.spawn_entity(item.clone());
    world.spawn_entity(arrow.clone());
    for _ in 0..40 {
        world.tick(&server);
    }
    for entity in [stand.get_entity(), item.get_entity()] {
        let (y, top) = (entity.pos.load().y, 70.2 + 1.1);
        assert!((y - top).abs() < 1e-6, "{} at {y}", entity.entity_type.id);
        assert!(entity.on_ground.load(Ordering::Relaxed));
    }
    let side = 8.3 - 0.55;
    assert!(arrow.flight.is_in_ground());
    assert!((arrow.entity.pos.load().x - side).abs() < 0.1);

    boxes.get_entity().remove();
    for _ in 0..60 {
        world.tick(&server);
    }
    for entity in [stand.get_entity(), item.get_entity(), arrow.get_entity()] {
        let y = entity.pos.load().y;
        assert!((y - 64.0).abs() < 0.1, "{} at {y}", entity.entity_type.id);
    }
    world.level.shutdown().await;
    Ok(())
}

/// How a cow gets from one side of the middle to the other.
fn path(world: &Arc<World>) -> Result<Path, &'static str> {
    let cow = LivingEntity::new(Entity::new(
        world.clone(),
        Vector3::new(4.5, 64.0, 8.5),
        &EntityType::COW,
    ));
    cow.entity.on_ground.store(true, Ordering::Relaxed);
    GroundPathNavigation::default()
        .create_path(&cow, Vector3::new(12.5, 64.0, 8.5), 0)
        .ok_or("no path")
}

#[tokio::test]
async fn paths_lead_around_boxes_like_around_blocks() -> TestResult {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    load_floor(&world, 0..0).await?;
    let straight = path(&world)?;

    // It touches the blocks from 8 to 9 and from 6 to 11.
    let boxes = world.add_solid_boxes(
        Vector3::new(8.3, 64.0, 6.1),
        vec![sized((0.0, 0.0, 0.0), (1.0, 2.0, 5.0))],
    )?;
    let around_boxes = path(&world)?;
    assert!(around_boxes.can_reach());
    boxes.get_entity().remove();
    assert!(path(&world)?.same_as_path(&straight));

    for pos in BlockPos::iterate(BlockPos::new(8, 64, 6), BlockPos::new(9, 65, 11)) {
        world.set_block_state(&pos, Block::STONE.default_state.id, BlockFlags::NOTIFY_ALL);
    }
    let around_blocks = path(&world)?;
    assert!(!around_blocks.same_as_path(&straight));
    assert!(around_boxes.same_as_path(&around_blocks));
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn paths_lead_over_bridges_of_boxes() -> TestResult {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    load_floor(&world, 6..11).await?;
    assert!(!path(&world)?.can_reach());

    // The second one is a step higher than the floor.
    for bottom in [63.0, 63.4] {
        let boxes = world.add_solid_boxes(
            Vector3::new(5.9, bottom, 7.2),
            vec![sized((0.0, 0.0, 0.0), (5.2, 1.0, 2.6))],
        )?;
        assert!(path(&world)?.can_reach(), "{bottom}");
        boxes.get_entity().remove();
        assert!(!path(&world)?.can_reach(), "{bottom}");
    }
    world.level.shutdown().await;
    Ok(())
}
