use crate::test_support::world;
use puffkin_core::entity::ai::control::{Control, MoveControlTrait};
use puffkin_core::entity::ai::pathfinder::node::Node;
use puffkin_core::entity::ai::pathfinder::path::Path;
use puffkin_core::entity::mob::{Mob, MobEntity};
use puffkin_core::entity::{Entity, EntityBase};
use puffkin_core::world::World;
use puffkin_data::attributes::Attributes;
use puffkin_data::entity::EntityType;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
use std::error::Error;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

type TestResult = Result<(), Box<dyn Error>>;

struct ProbeMob {
    mob: MobEntity,
    immobile: bool,
}

impl Mob for ProbeMob {
    fn get_mob_entity(&self) -> &MobEntity {
        &self.mob
    }

    fn is_mob_immobile(&self) -> bool {
        self.immobile || self.mob.living_entity.is_dead_or_dying()
    }
}

struct ProbeControl(Arc<AtomicUsize>);

impl Control for ProbeControl {}

impl MoveControlTrait for ProbeControl {
    fn tick(&mut self, mob: &dyn Mob) {
        self.0.fetch_add(1, Ordering::Relaxed);
        let living = &mob.get_mob_entity().living_entity;
        living.entity.velocity.store(Vector3::new(0.002, 0.0, 0.0));
        living.movement_input.store(Vector3::new(0.0, 0.0, 0.5));
    }
}

fn probe(world: Arc<World>, calls: Arc<AtomicUsize>) -> ProbeMob {
    let mob = MobEntity::new(Entity::new(
        world,
        Vector3::new(0.0, 64.0, 0.0),
        &EntityType::COW,
    ));
    mob.living_entity.entity.set_rotation(0.0, 0.0);
    *mob.move_control
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Box::new(ProbeControl(calls));
    ProbeMob {
        mob,
        immobile: false,
    }
}

#[tokio::test]
async fn bat_does_not_push_overlapping_mobs() -> TestResult {
    use puffkin_mobs::mob::bat::BatEntity;

    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let bat = BatEntity::new(Entity::new(
        world.clone(),
        Vector3::new(0.0, 64.0, 0.0),
        &EntityType::BAT,
    ));
    let other = Arc::new(probe(world.clone(), Arc::new(AtomicUsize::new(0))));
    other.get_entity().set_pos(Vector3::new(0.1, 64.0, 0.0));
    world.add_entity_silent(bat.clone());
    world.add_entity_silent(other.clone());

    bat.mob_entity.living_entity.push_entities(bat.as_ref());
    let other_velocity = other.get_entity().velocity.load();
    other.mob.living_entity.push_entities(other.as_ref());
    let bat_velocity = bat.get_entity().velocity.load();
    world.level.shutdown().await;

    assert!(!bat.is_pushable());
    assert_eq!(other_velocity, Vector3::new(0.0, 0.0, 0.0));
    assert_eq!(bat_velocity, Vector3::new(0.0, 0.0, 0.0));
    Ok(())
}

#[tokio::test]
async fn flying_applies_air_physics_before_bat_vertical_damping() -> TestResult {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    world.level.loaded_chunks.insert(
        puffkin_util::math::vector2::Vector2::new(0, 0),
        puffkin_world::chunk::ChunkData::empty_sync(0, 0),
    );
    let bat = puffkin_mobs::mob::bat::BatEntity::new(Entity::new(
        world.clone(),
        Vector3::new(0.5, 64.0, 0.5),
        &EntityType::BAT,
    ));
    bat.set_roosting(false);
    let entity = bat.get_entity();
    entity.velocity.store(Vector3::new(0.0, 0.5, 0.0));
    bat.mob_entity.living_entity.travel_in_air(bat.as_ref());
    let moved_y = entity.pos.load().y;
    bat.post_tick();
    let velocity_y = entity.velocity.load().y;
    world.level.shutdown().await;

    assert!((moved_y - 64.5).abs() < 1.0e-7);
    assert!((velocity_y - 0.24696).abs() < 1.0e-7);
    Ok(())
}

#[tokio::test]
async fn dolphin_water_travel_consumes_control_speed_and_unscaled_direction() -> TestResult {
    use puffkin_mobs::passive::dolphin::DolphinEntity;
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let dolphin = DolphinEntity::new(Entity::new(
        world.clone(),
        Vector3::new(0.0, 64.0, 0.0),
        &EntityType::DOLPHIN,
    ));
    let living = &dolphin.mob_entity.living_entity;
    living.entity.set_rotation(0.0, 0.0);
    living.set_attribute_base(&Attributes::MOVEMENT_SPEED, 0.4);
    living.entity.touching_water.store(true, Ordering::Relaxed);
    {
        let mut navigator = dolphin
            .mob_entity
            .navigator
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        navigator.move_to_path(
            Some(Path::new(
                vec![Node::new(BlockPos::new(0, 64, 8))],
                BlockPos::new(0, 64, 8),
                true,
            )),
            0.5,
            living,
        )
    };
    let input = {
        let mut control = dolphin
            .mob_entity
            .move_control
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        control.set_wanted_position(0.0, 64.0, 8.0, 0.5);
        control.tick(&*dolphin);
        living.movement_input.load()
    };
    living.travel_in_fluid(&*dolphin, true);
    let position = living.entity.pos.load();
    let velocity = living.entity.velocity.load();
    world.level.loaded_chunks.insert(
        puffkin_util::math::vector2::Vector2::new(0, 0),
        puffkin_world::chunk::ChunkData::empty_sync(0, 0),
    );
    world.set_block_state(
        &BlockPos::new(0, 64, 1),
        puffkin_data::Block::STONE.default_state.id,
        puffkin_world::world::BlockFlags::SKIP_BLOCK_ADDED_CALLBACK
            | puffkin_world::world::BlockFlags::UPDATE_KNOWN_SHAPE,
    );
    living.entity.set_pos(Vector3::new(0.5, 64.0, 0.5));
    living.entity.velocity.store(Vector3::new(0.0, 0.0, 1.0));
    living.travel_in_fluid(&*dolphin, true);
    let wall_velocity = living.entity.velocity.load();
    let wall_collision = living.entity.horizontal_collision.load(Ordering::Relaxed);
    world.level.shutdown().await;
    assert!(wall_collision);
    assert!(wall_velocity.y < 0.0);
    assert!((input.z - 0.2).abs() < 1.0e-7);
    assert!((position.z - 0.0008).abs() < 1.0e-9);
    assert!((velocity.z - 0.00072).abs() < 1.0e-9);
    assert!((velocity.y + 0.0005).abs() < 1.0e-9);
    Ok(())
}

#[tokio::test]
async fn installed_bee_look_control_pauses_while_angry() -> TestResult {
    use puffkin_mobs::passive::bee::BeeEntity;
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let bee = BeeEntity::new(Entity::new(
        world.clone(),
        Vector3::new(0.0, 64.0, 0.0),
        &EntityType::BEE,
    ));
    let entity = &bee.mob_entity.living_entity.entity;
    entity.pitch.store(30.0);
    bee.neutral_data
        .anger_end_time
        .store(100, Ordering::Relaxed);
    let angry_pitch = {
        let mut look = bee
            .mob_entity
            .look_control
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        look.tick(&*bee);
        entity.pitch.load()
    };
    assert_eq!(angry_pitch, 30.0);
    bee.neutral_data.anger_end_time.store(-1, Ordering::Relaxed);
    let pitch = {
        let mut look = bee
            .mob_entity
            .look_control
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        look.tick(&*bee);
        entity.pitch.load()
    };
    world.level.shutdown().await;
    assert_eq!(pitch, 0.0);
    Ok(())
}

#[tokio::test]
async fn no_ai_pauses_species_decisions_while_age_still_advances() -> TestResult {
    use puffkin_core::entity::ageable::AgeableMob;
    use puffkin_mobs::passive::bee::BeeEntity;
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let bee = BeeEntity::new(Entity::new(
        world.clone(),
        Vector3::new(0.0, 64.0, 0.0),
        &EntityType::BEE,
    ));
    bee.set_age(-20);
    bee.set_has_stung(true);
    bee.time_since_sting.store(100, Ordering::Relaxed);
    bee.mob_entity.set_no_ai(true);
    bee.mob_tick(&*bee);
    bee.mob_entity.living_entity.tick_movement(&*bee);
    assert_eq!(bee.get_age(), -19);
    assert_eq!(bee.time_since_sting.load(Ordering::Relaxed), 100);
    bee.mob_entity.set_no_ai(false);
    bee.mob_tick(&*bee);
    bee.mob_entity.living_entity.tick_movement(&*bee);
    let age = bee.get_age();
    let sting = bee.time_since_sting.load(Ordering::Relaxed);
    world.level.shutdown().await;
    assert_eq!(age, -18);
    assert_eq!(sting, 101);
    Ok(())
}

#[tokio::test]
async fn ageable_mobs_grow_once_per_ai_step_without_tick_count() -> TestResult {
    use puffkin_core::entity::ageable::AgeableMob;
    use puffkin_mobs::passive::cow::CowEntity;
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let cow = CowEntity::new(Entity::new(
        world.clone(),
        Vector3::new(0.0, 64.0, 0.0),
        &EntityType::COW,
    ));
    cow.set_age(-20);
    let entity = &cow.mob_entity.living_entity.entity;
    entity.tick_count.store(7, Ordering::Relaxed);
    cow.mob_entity.living_entity.tick_movement(&*cow);
    let age = cow.get_age();
    let tick_count = entity.tick_count.load(Ordering::Relaxed);
    world.level.shutdown().await;
    assert_eq!(age, -19);
    assert_eq!(tick_count, 7);
    Ok(())
}
