use crate::test_support::world;
use puffkin_core::entity::ai::brain::memory::types;
use puffkin_core::entity::ai::brain::sensing::Sensor;
use puffkin_core::entity::ai::brain::{BrainState, BrainTick};
use puffkin_core::entity::{Entity, EntityBase};
use puffkin_core::world::World;
use puffkin_data::damage::DamageType;
use puffkin_data::entity::EntityType;
use puffkin_mobs::ai::brain::sensing::hurt_by::HurtBySensor;
use puffkin_mobs::ai::brain::sensing::nearest_living_entities::NearestLivingEntitySensor;
use puffkin_mobs::passive::cow::CowEntity;
use puffkin_util::math::vector3::Vector3;
use std::sync::Arc;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn cow(world: &Arc<World>, x: f64) -> Arc<CowEntity> {
    CowEntity::new(Entity::new(
        world.clone(),
        Vector3::new(x, 64.0, 0.0),
        &EntityType::COW,
    ))
}

fn sense(sensor: &mut dyn Sensor, world: &Arc<World>, body: &CowEntity) -> BrainState {
    let mut state = BrainState::default();
    for id in sensor.requires() {
        state.register_memory(*id);
    }
    sensor.do_tick(&mut BrainTick {
        state: &mut state,
        world,
        mob: body,
        time: 0,
    });
    state
}

fn ids(entities: &[Arc<dyn EntityBase>]) -> Vec<i32> {
    entities
        .iter()
        .map(|entity| entity.get_entity().entity_id)
        .collect()
}

#[tokio::test]
async fn nearest_living_entities_are_alive_in_range_and_nearest_first() -> TestResult {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let body = cow(&world, 0.0);
    let far = cow(&world, 6.0);
    let near = cow(&world, 2.0);
    let dead = cow(&world, 1.0);
    let out_of_range = cow(&world, 40.0);
    dead.mob_entity.living_entity.health.store(0.0);
    world.entities.store(Arc::new(vec![
        body.clone(),
        far.clone(),
        near.clone(),
        dead,
        out_of_range,
    ]));

    let state = sense(&mut NearestLivingEntitySensor, &world, &body);
    world.level.shutdown().await;

    let nearby = state
        .get(types::NEAREST_LIVING_ENTITIES)
        .map(|entities| ids(entities));
    assert_eq!(
        nearby,
        Some(vec![
            near.get_entity().entity_id,
            far.get_entity().entity_id
        ])
    );
    assert!(state.has_memory_value(types::NEAREST_VISIBLE_LIVING_ENTITIES.id()));
    Ok(())
}

#[tokio::test]
async fn hurt_by_remembers_the_attacker_until_it_is_gone() -> TestResult {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let body = cow(&world, 0.0);
    let attacker = cow(&world, 1.0);
    world
        .entities
        .store(Arc::new(vec![body.clone(), attacker.clone()]));
    body.mob_entity.living_entity.damage_with_context(
        &*body,
        1.0,
        DamageType::MOB_ATTACK,
        None,
        Some(&*attacker),
        Some(&*attacker),
    );

    let mut sensor = HurtBySensor;
    let hurt = sense(&mut sensor, &world, &body);
    let remembered = hurt
        .get(types::HURT_BY_ENTITY)
        .map(|entity| entity.get_entity().entity_id);
    let mut state = hurt;
    attacker.get_entity().remove();
    sensor.do_tick(&mut BrainTick {
        state: &mut state,
        world: &world,
        mob: &*body,
        time: 1,
    });
    world.level.shutdown().await;

    assert!(state.has_memory_value(types::HURT_BY.id()));
    assert_eq!(remembered, Some(attacker.get_entity().entity_id));
    assert!(!state.has_memory_value(types::HURT_BY_ENTITY.id()));
    Ok(())
}
