use crate::test_support::world;
use puffkin_core::entity::ai::goal::Goal;
use puffkin_core::entity::mob::Mob;
use puffkin_core::entity::mob::raider::{HoldGroundAttackGoal, Raider};
use puffkin_core::entity::r#type::from_type;
use puffkin_core::world::raid::Raid;
use puffkin_data::entity::EntityType;
use puffkin_util::Difficulty;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
use puffkin_util::random::RandomSource;
use uuid::Uuid;

#[tokio::test]
async fn joining_a_wave_gives_an_active_raid() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let vindicator = from_type(
        &EntityType::VINDICATOR,
        Vector3::new(0.5, 64.0, 0.5),
        &world,
        Uuid::new_v4(),
    );
    let has_raid = || {
        vindicator
            .get_mob()
            .and_then(Mob::as_raider)
            .is_some_and(Raider::has_active_raid)
    };
    let raid = || {
        Raid::new(
            1,
            BlockPos::new(0, 64, 0),
            Difficulty::Hard,
            RandomSource::default(),
        )
    };
    let raids = || {
        world
            .raids
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    };

    assert!(!has_raid());
    raids()
        .raid_map
        .entry(1)
        .or_insert_with(raid)
        .join_raid(1, Uuid::new_v4(), &vindicator);
    assert!(has_raid());
    if let Some(raid) = raids().get_mut(1) {
        raid.active = false;
    }
    assert!(!has_raid());
    raids().raid_map.remove(&1);
    assert!(!has_raid());
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn patrol_holds_ground_until_the_target_is_close() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let spawn = |entity_type, x| {
        from_type(
            entity_type,
            Vector3::new(x, 64.0, 0.5),
            &world,
            Uuid::new_v4(),
        )
    };
    let vindicator = spawn(&EntityType::VINDICATOR, 0.5);
    let cow = spawn(&EntityType::COW, 14.5);
    let mob = vindicator.get_mob().ok_or("not a mob")?;
    mob.as_raider().ok_or("not a raider")?.set_patrolling(true);
    mob.get_mob_entity().set_target(Some(cow.clone()));
    let mut goal = HoldGroundAttackGoal::new(10.0);

    assert!(goal.can_start(mob));
    goal.tick(mob);
    assert!(goal.should_continue(mob));
    cow.get_entity().set_pos(Vector3::new(3.5, 64.0, 0.5));
    goal.tick(mob);
    assert!(mob.get_mob_entity().is_attacking());
    assert!(!goal.should_continue(mob));
    world.level.shutdown().await;
    Ok(())
}
