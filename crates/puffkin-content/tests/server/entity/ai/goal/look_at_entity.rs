use crate::test_support::world;
use puffkin_core::entity::Entity;
use puffkin_core::entity::ai::goal::Goal;
use puffkin_core::entity::ai::goal::look_at_entity::{LookAtEntityGoal, LookTargetSlot};
use puffkin_core::entity::mob::Mob;
use puffkin_data::entity::EntityType;
use puffkin_mobs::passive::cow::CowEntity;
use puffkin_util::math::vector3::Vector3;
use std::sync::{Arc, PoisonError};

#[tokio::test]
async fn a_target_set_through_the_slot_is_looked_at_and_cleared_again()
-> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let spawn = |x: f64| {
        CowEntity::new(Entity::new(
            world.clone(),
            Vector3::new(x, 64.0, 0.5),
            &EntityType::COW,
        ))
    };
    let looker = spawn(0.5);
    let target = spawn(4.5);
    let mob: Arc<dyn Mob> = looker.clone();
    let slot = Arc::new(LookTargetSlot::default());
    let mut goal =
        LookAtEntityGoal::new(Arc::downgrade(&mob), &EntityType::PLAYER, 6.0, 1.0, false)
            .with_target_slot(slot.clone());

    assert!(
        !goal.can_start(looker.as_ref()),
        "no player and nothing set"
    );

    slot.set_target(Some(target));
    assert!(
        goal.can_start(looker.as_ref()),
        "the slot target was not used"
    );
    goal.start(looker.as_ref());
    goal.tick(looker.as_ref());
    let looked_at = looker
        .get_mob_entity()
        .look_control
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .wanted_position();
    assert!(looked_at.is_some_and(|pos| (pos.x - 4.5).abs() < 1e-9));

    slot.set_target(None);
    assert!(
        !goal.should_continue(looker.as_ref()),
        "the cleared target was kept"
    );
    world.level.shutdown().await;
    Ok(())
}
