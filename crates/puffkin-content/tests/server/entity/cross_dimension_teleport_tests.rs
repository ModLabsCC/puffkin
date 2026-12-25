use crate::test_support::world_in_dimension;
use puffkin_core::entity::RemovalReason;
use puffkin_core::entity::r#type::from_type;
use puffkin_core::plugin::api::events::player::player_teleport::TeleportCause;
use puffkin_data::dimension::Dimension;
use puffkin_data::entity::EntityType;
use puffkin_util::math::vector3::Vector3;
use std::sync::Arc;
use uuid::Uuid;

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[tokio::test]
async fn teleport_moves_non_player_entity_across_worlds() -> TestResult {
    let overworld_dir = tempfile::tempdir()?;
    let end_dir = tempfile::tempdir()?;
    let overworld = world_in_dimension(&overworld_dir, Dimension::OVERWORLD.clone());
    let end_world = world_in_dimension(&end_dir, Dimension::THE_END.clone());

    let start = Vector3::new(0.5, 64.0, 0.5);
    let dest = Vector3::new(100.5, 50.0, 0.5);

    let vex_uuid = Uuid::new_v4();
    let vex = from_type(&EntityType::VEX, start, &overworld, vex_uuid);
    let holder = from_type(&EntityType::COW, start, &overworld, Uuid::new_v4());
    assert!(overworld.add_entity_silent(vex.clone()));
    assert!(overworld.add_entity_silent(holder.clone()));
    vex.get_mob()
        .ok_or("vex is not a mob")?
        .get_mob_entity()
        .set_target(Some(holder.clone()));
    assert!(vex.get_entity().leash_to(holder.clone()));

    vex.teleport(dest, Some(90.0), Some(15.0), end_world.clone());

    assert!(vex.get_entity().removal_reason.load() == Some(RemovalReason::ChangedDimension));
    assert!(overworld.get_entity_by_uuid(vex_uuid).is_none());
    let new_vex = end_world
        .get_entity_by_uuid(vex_uuid)
        .ok_or("vex missing in destination world")?;
    assert_ne!(new_vex.get_entity().entity_id, vex.get_entity().entity_id);
    assert!(Arc::ptr_eq(&new_vex.get_entity().world.load(), &end_world));
    assert_eq!(new_vex.get_entity().pos.load(), dest);
    assert_eq!(new_vex.get_entity().last_pos.load(), dest);
    assert_eq!(new_vex.get_entity().head_yaw.load(), 90.0);
    assert!(!new_vex.get_entity().is_leashed());
    assert!(
        new_vex
            .get_mob()
            .ok_or("new vex is not a mob")?
            .get_mob_entity()
            .get_target()
            .is_none()
    );

    let dragon_uuid = Uuid::new_v4();
    let dragon = from_type(&EntityType::ENDER_DRAGON, dest, &end_world, dragon_uuid);
    let wither = from_type(&EntityType::WITHER, dest, &end_world, Uuid::new_v4());
    assert!(end_world.add_entity_silent(dragon.clone()));
    assert!(!dragon.can_use_portal());
    assert!(!wither.can_use_portal());
    assert!(dragon.get_entity().has_line_of_sight(new_vex.get_entity()));
    assert!(!dragon.get_entity().has_line_of_sight(holder.get_entity()));
    // Vanilla `teleport` returns null when the dragon cannot change world.
    assert_eq!(
        dragon.teleport_with_cause(start, None, None, overworld.clone(), TeleportCause::Unknown),
        None
    );
    assert!(end_world.get_entity_by_uuid(dragon_uuid).is_some());
    assert!(overworld.get_entity_by_uuid(dragon_uuid).is_none());
    assert_eq!(
        dragon.teleport_with_cause(start, None, None, end_world.clone(), TeleportCause::Unknown),
        Some(start)
    );

    overworld.level.shutdown().await;
    end_world.level.shutdown().await;
    Ok(())
}
