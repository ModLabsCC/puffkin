use crate::test_support::world;
use puffkin_core::entity::ai::goal::goal_selector::GoalSelector;
use puffkin_core::entity::ai::goal::{Controls, Goal};
use puffkin_core::entity::mob::Mob;
use puffkin_core::entity::vehicle::boat::BoatEntity;
use puffkin_core::entity::{Entity, EntityBase};
use puffkin_data::attributes::Attributes;
use puffkin_data::entity::EntityType;
use puffkin_mobs::mob::slime::SlimeEntity;
use puffkin_mobs::passive::cow::CowEntity;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering::Relaxed;

struct ControlProbe(Controls, Arc<AtomicBool>);

#[tokio::test]
async fn audited_reach_covers_entity_collisions_at_an_increased_step_height()
-> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let cow = CowEntity::new(Entity::new(
        world.clone(),
        Vector3::new(0.0, 64.0, 0.0),
        &EntityType::COW,
    ));
    cow.get_mob_entity()
        .living_entity
        .update_attribute(&Attributes::STEP_HEIGHT, |attribute| {
            attribute.base_value = 10.0;
            attribute.mark_dirty();
        });
    let shulker = puffkin_mobs::mob::shulker::ShulkerEntity::new(Entity::new(
        world.clone(),
        Vector3::new(0.5, 74.0, 0.5),
        &EntityType::SHULKER,
    ));
    let reach = cow
        .get_mob_entity()
        .audited_reach(cow.as_ref())
        .ok_or("missing audited reach")?;
    let body = reach
        .bounding_box
        .expand(reach.motion.0, reach.motion.1, reach.motion.0);
    assert!(body.intersects(&shulker.get_entity().bounding_box.load()));
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn audited_reach_covers_a_route_after_the_mob_grows_up()
-> Result<(), Box<dyn std::error::Error>> {
    use puffkin_core::entity::ai::pathfinder::{node::Node, path::Path};

    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let cow = CowEntity::new(Entity::new(
        world.clone(),
        Vector3::new(0.0, 64.0, 0.0),
        &EntityType::COW,
    ));
    let mob = cow.get_mob_entity();
    let standing = mob
        .audited_reach(cow.as_ref())
        .ok_or("missing adult reach")?;
    let destination = BlockPos::new(8, 64, 0);
    assert!(
        mob.navigator
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .move_to_path(
                Some(Path::new(vec![Node::new(destination)], destination, true)),
                1.25,
                &mob.living_entity,
            )
    );
    cow.get_entity().age.store(-1, Relaxed);
    let baby = mob
        .audited_reach(cow.as_ref())
        .ok_or("missing baby reach")?;
    cow.get_entity().age.store(0, Relaxed);
    let grown = mob
        .audited_reach(cow.as_ref())
        .ok_or("missing grown reach")?;
    assert!(baby.motion.0 > standing.motion.0);
    assert_eq!(grown.motion, baby.motion);
    cow.get_entity().age.store(-1, Relaxed);
    mob.navigator
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .set_speed(1.0);
    let slower_route = mob
        .audited_reach(cow.as_ref())
        .ok_or("missing slower route reach")?;
    assert_eq!(slower_route.motion, baby.motion);
    cow.get_entity().age.store(0, Relaxed);
    mob.navigator
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get_path_mut()
        .ok_or("missing retained path")?
        .advance();
    let done = mob
        .audited_reach(cow.as_ref())
        .ok_or("missing done reach")?;
    assert_eq!(done.motion, standing.motion);
    world.level.shutdown().await;
    Ok(())
}

impl Goal for ControlProbe {
    fn can_start(&mut self, _mob: &dyn Mob) -> bool {
        true
    }
    fn tick(&mut self, _mob: &dyn Mob) {
        self.1.store(true, Relaxed);
    }
    fn controls(&self) -> Controls {
        self.0
    }
}

fn run_controlled_goals(mob: &dyn Mob) -> [bool; 3] {
    let entity = mob.get_mob_entity();
    entity.clear_ai_goals(mob);
    let ran: [Arc<AtomicBool>; 3] = std::array::from_fn(|_| Arc::new(AtomicBool::new(false)));
    {
        let goals = &entity.goals_selector;
        for (control, observed) in [Controls::MOVE, Controls::LOOK, Controls::JUMP]
            .into_iter()
            .zip(&ran)
        {
            goals.add_goal(0, Box::new(ControlProbe(control, observed.clone())));
        }
    }
    mob.update_control_flags();
    GoalSelector::tick(&entity.goals_selector, mob);
    ran.map(|ran| ran.load(Relaxed))
}

#[tokio::test]
async fn control_flags_use_the_controlling_passenger_and_boat_state()
-> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let cow = CowEntity::new(Entity::new(
        world.clone(),
        Vector3::new(0.0, 64.0, 0.0),
        &EntityType::COW,
    ));
    let rider = CowEntity::new(Entity::new(
        world.clone(),
        Vector3::new(0.0, 64.0, 0.0),
        &EntityType::COW,
    ));
    cow.get_entity()
        .passengers
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .push(rider.clone());
    assert_eq!(run_controlled_goals(&*cow), [false, false, false]);
    let slime = SlimeEntity::new(Entity::new(
        world.clone(),
        Vector3::new(0.0, 64.0, 0.0),
        &EntityType::SLIME,
    ));
    {
        let mut passengers = cow
            .get_entity()
            .passengers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        passengers.insert(0, slime);
    };
    assert_eq!(run_controlled_goals(&*cow), [true, true, true]);
    cow.get_entity()
        .passengers
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clear();
    let boat: Arc<dyn EntityBase> = Arc::new(BoatEntity::new(Entity::new(
        world.clone(),
        Vector3::new(0.0, 64.0, 0.0),
        &EntityType::OAK_BOAT,
    )));
    cow.get_entity().set_vehicle(Some(Arc::downgrade(&boat)));
    let boat_controls = run_controlled_goals(&*cow);
    let chest_boat: Arc<dyn EntityBase> = Arc::new(BoatEntity::new(Entity::new(
        world.clone(),
        Vector3::new(0.0, 64.0, 0.0),
        &EntityType::OAK_CHEST_BOAT,
    )));
    cow.get_entity()
        .set_vehicle(Some(Arc::downgrade(&chest_boat)));
    let chest_boat_controls = run_controlled_goals(&*cow);
    world.level.shutdown().await;
    assert_eq!(boat_controls, [true, true, false]);
    assert_eq!(chest_boat_controls, [true, true, false]);
    Ok(())
}

#[tokio::test]
async fn riders_steer_the_mob_they_control() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let cow = CowEntity::new(Entity::new(
        world.clone(),
        Vector3::new(0.0, 64.0, 0.0),
        &EntityType::COW,
    ));
    let rider = CowEntity::new(Entity::new(
        world.clone(),
        Vector3::new(0.0, 64.0, 0.0),
        &EntityType::COW,
    ));
    cow.get_entity()
        .passengers
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .push(rider.clone());
    let cow_base: Arc<dyn EntityBase> = cow.clone();
    rider
        .get_entity()
        .set_vehicle(Some(Arc::downgrade(&cow_base)));
    rider.get_mob_entity().steered().navigator().set_progress(
        puffkin_core::entity::ai::pathfinder::NavigatorGoal::new(
            Vector3::new(0.0, 64.0, 0.0),
            Vector3::new(8.0, 64.0, 0.0),
            1.0,
        ),
    );
    let cow_navigating = !cow
        .get_mob_entity()
        .navigator
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .is_idle();
    let rider_navigating = !rider
        .get_mob_entity()
        .navigator
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .is_idle();
    cow.get_mob_entity().set_no_ai(true);
    let steers_itself = std::ptr::eq(
        rider.get_mob_entity().steered().mob_entity(),
        rider.get_mob_entity(),
    );
    world.level.shutdown().await;
    assert!(cow_navigating);
    assert!(!rider_navigating);
    assert!(steers_itself);
    Ok(())
}

#[tokio::test]
async fn animal_server_ai_step_clears_love_when_age_is_nonzero()
-> Result<(), Box<dyn std::error::Error>> {
    use puffkin_core::entity::ageable::AgeableMob;
    use puffkin_mobs::passive::armadillo::ArmadilloEntity;

    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let armadillo = ArmadilloEntity::new(Entity::new(
        world.clone(),
        Vector3::new(0.5, 64.0, 0.5),
        &EntityType::ARMADILLO,
    ));

    armadillo.mob_entity.set_love_ticks(600, None);
    armadillo
        .mob_entity
        .server_ai_step(armadillo.as_ref(), armadillo.as_ref());
    let adult_in_love = armadillo.mob_entity.is_in_love();

    armadillo.set_age(6000);
    armadillo
        .mob_entity
        .server_ai_step(armadillo.as_ref(), armadillo.as_ref());
    let cooldown_in_love = armadillo.mob_entity.is_in_love();

    armadillo.set_baby(true);
    armadillo.mob_entity.set_love_ticks(600, None);
    armadillo
        .mob_entity
        .server_ai_step(armadillo.as_ref(), armadillo.as_ref());
    let baby_in_love = armadillo.mob_entity.is_in_love();

    world.level.shutdown().await;
    assert!(adult_in_love);
    assert!(!cooldown_in_love);
    assert!(!baby_in_love);
    Ok(())
}
