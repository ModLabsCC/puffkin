use crate::test_support::world;
use puffkin_core::entity::Entity;
use puffkin_core::entity::ai::pathfinder::node::Node;
use puffkin_core::entity::ai::pathfinder::path::Path;
use puffkin_core::entity::ai::pathfinder::{
    FlyingPathNavigation, PathNavigationTrait, WaterBoundPathNavigation,
};
use puffkin_core::entity::living::LivingEntity;
use puffkin_core::world::World;
use puffkin_data::entity::EntityType;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
use std::sync::Arc;
use std::sync::atomic::Ordering;

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[tokio::test]
async fn flying_navigation_advances_from_the_start_node_and_gains_height() -> TestResult {
    use puffkin_core::entity::ai::control::MoveControlTrait;
    use puffkin_mobs::passive::allay::AllayEntity;

    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let allay = AllayEntity::new(puffkin_core::entity::Entity::new(
        world.clone(),
        Vector3::new(0.5, 64.0, 0.5),
        &EntityType::ALLAY,
    ));
    let living = &allay.mob_entity.living_entity;
    living.entity.on_ground.store(true, Ordering::Relaxed);
    let mut navigation = FlyingPathNavigation::new();
    let target = BlockPos::new(2, 66, 0);
    navigation.move_to_path(
        Some(Path::new(
            vec![
                Node::new(BlockPos::new(0, 64, 0)),
                Node::new(BlockPos::new(1, 65, 0)),
                Node::new(target),
            ],
            target,
            true,
        )),
        1.0,
        living,
    );
    let next = navigation.tick(living).ok_or("missing flight waypoint")?;
    assert_eq!(
        navigation.get_path().map(Path::get_next_node_index),
        Some(1)
    );
    assert_eq!(next.position, Vector3::new(1.5, 65.0, 0.5));
    let mut control =
        puffkin_core::entity::ai::control::flying_move_control::FlyingMoveControl::new(20, true);
    for _ in 0..80 {
        if let Some(next) = navigation.tick(living) {
            control.set_wanted_position(
                next.position.x,
                next.position.y,
                next.position.z,
                next.speed_modifier,
            );
        }
        control.tick(allay.as_ref());
        living.travel_flying(allay.as_ref());
    }
    let pos = living.entity.pos.load();
    world.level.shutdown().await;
    assert!(pos.y > 65.0, "Allay failed to gain height: {pos:?}");
    assert!(
        pos.x > 1.0,
        "Allay stayed around its starting node: {pos:?}"
    );
    Ok(())
}

#[tokio::test]
async fn flying_navigation_cuts_a_corner_when_the_flight_line_is_clear() -> TestResult {
    use puffkin_mobs::passive::allay::AllayEntity;

    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let allay = AllayEntity::new(puffkin_core::entity::Entity::new(
        world.clone(),
        Vector3::new(1.0, 64.0, 0.5),
        &EntityType::ALLAY,
    ));
    let living = &allay.mob_entity.living_entity;
    let mut navigation = FlyingPathNavigation::new();
    let target = BlockPos::new(4, 64, 0);
    navigation.move_to_path(
        Some(Path::new(
            vec![
                Node::new(BlockPos::new(2, 64, 0)),
                Node::new(BlockPos::new(3, 64, 0)),
                Node::new(target),
            ],
            target,
            true,
        )),
        1.0,
        living,
    );
    navigation.tick(living);
    let next_index = navigation.get_path().map(Path::get_next_node_index);
    world.level.shutdown().await;
    assert_eq!(next_index, Some(1));
    Ok(())
}

fn living(world: Arc<World>, entity_type: &'static EntityType) -> LivingEntity {
    LivingEntity::new(Entity::new(
        world,
        Vector3::new(0.5, 64.0, 0.5),
        entity_type,
    ))
}

#[tokio::test]
async fn fish_paths_cross_water_plants() -> TestResult {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let chunk = puffkin_world::chunk::ChunkData::empty_sync(0, 0);
    for z in 0..=4 {
        chunk.set_block_absolute_y(0, 64, z, puffkin_data::Block::WATER.default_state.id);
    }
    world.level.loaded_chunks.insert(
        puffkin_util::math::vector2::Vector2::new(0, 0),
        chunk.clone(),
    );
    let living = living(world.clone(), &EntityType::COD);
    living.entity.touching_water.store(true, Ordering::Relaxed);
    for plant in [
        &puffkin_data::Block::SEAGRASS,
        &puffkin_data::Block::TALL_SEAGRASS,
        &puffkin_data::Block::KELP,
        &puffkin_data::Block::KELP_PLANT,
    ] {
        chunk.set_block_absolute_y(0, 64, 2, plant.default_state.id);
        let mut navigation = WaterBoundPathNavigation::new(false);
        let path = navigation.create_path(&living, Vector3::new(0.5, 64.0, 4.5), 0);
        assert!(
            path.is_some_and(|path| path.can_reach()),
            "{} blocked the water corridor",
            plant.name
        );
    }
    world.level.shutdown().await;
    Ok(())
}
