use crate::test_support::world;
use puffkin_core::entity::Entity;
use puffkin_core::entity::ai::goal::Goal;
use puffkin_core::entity::ai::goal::wander_around::WanderAroundGoal;
use puffkin_core::entity::mob::Mob;
use puffkin_data::entity::EntityType;
use puffkin_mobs::passive::cow::CowEntity;
use puffkin_util::math::vector3::Vector3;
use std::sync::atomic::Ordering::Relaxed;

#[tokio::test]
async fn idle_mobs_only_stroll_when_forced() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let cow = CowEntity::new(Entity::new(
        world.clone(),
        Vector3::new(0.0, 64.0, 0.0),
        &EntityType::COW,
    ));
    let mut goal = WanderAroundGoal::with_interval(1.0, 1)
        .with_position(|_| Some(Vector3::new(1.0, 64.0, 0.0)), 0.0);
    let idle = &cow.get_mob_entity().living_entity.no_action_time;
    idle.store(99, Relaxed);
    assert!(goal.can_start(cow.as_ref()));
    idle.store(100, Relaxed);
    assert!(!goal.can_start(cow.as_ref()));
    goal.trigger();
    assert!(goal.can_start(cow.as_ref()));
    assert!(!goal.can_start(cow.as_ref()));
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn idle_golems_can_start_village_goals() -> Result<(), Box<dyn std::error::Error>> {
    use puffkin_mobs::ai::goal::{
        golem_random_stroll_in_village::golem_random_stroll_in_village,
        move_back_to_village::move_back_to_village,
    };
    use puffkin_mobs::passive::iron_golem::IronGolemEntity;

    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let golem = IronGolemEntity::new(Entity::new(
        world.clone(),
        Vector3::new(0.0, 64.0, 0.0),
        &EntityType::IRON_GOLEM,
    ));
    golem
        .get_mob_entity()
        .living_entity
        .no_action_time
        .store(100, Relaxed);
    for goal in [
        golem_random_stroll_in_village(0.6),
        move_back_to_village(0.6),
    ] {
        let mut goal = goal
            .with_start_condition(|_| true)
            .with_position(|_| Some(Vector3::new(1.0, 64.0, 0.0)), 0.0);
        goal.set_interval(1);
        assert!(goal.can_start(golem.as_ref()));
    }
    world.level.shutdown().await;
    Ok(())
}
