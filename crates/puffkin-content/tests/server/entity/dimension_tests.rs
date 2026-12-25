use crate::test_support::world;
use puffkin_core::entity::decoration::armor_stand::ArmorStandEntity;
use puffkin_core::entity::interaction::InteractionEntity;
use puffkin_core::entity::{Entity, EntityBase};
use puffkin_data::entity::{EntityPose, EntityType};
use puffkin_mobs::mob::warden::WardenEntity;
use puffkin_mobs::passive::sniffer::{SnifferEntity, SnifferState};
use puffkin_util::math::vector3::Vector3;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

#[tokio::test]
async fn horizontal_shell_displacement_preserves_client_ground_state() -> TestResult {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let shulker = puffkin_mobs::mob::shulker::ShulkerEntity::new(Entity::new(
        world.clone(),
        Vector3::new(0.5, 64.0, 0.5),
        &EntityType::SHULKER,
    ));
    world.spawn_entity(shulker.clone());
    let player = Entity::new(
        world.clone(),
        Vector3::new(0.5, 65.0, 0.5),
        &EntityType::PLAYER,
    );
    player
        .on_ground
        .store(true, std::sync::atomic::Ordering::Relaxed);
    player.move_by_shulker(&player, Vector3::new(0.1, 0.0, 0.0));
    assert!(player.on_ground.load(std::sync::atomic::Ordering::Relaxed));
    assert!(player.supporting_block_pos.load().is_none());
    player.move_by_shulker(&player, Vector3::new(1.0, 0.0, 0.0));
    assert!(player.on_ground.load(std::sync::atomic::Ordering::Relaxed));
    player.set_pos(Vector3::new(0.5, 64.5, 1.2));
    player.move_by_shulker(&player, Vector3::new(0.1, 0.0, 0.0));
    assert!(player.on_ground.load(std::sync::atomic::Ordering::Relaxed));
    shulker
        .get_living_entity()
        .ok_or("missing living entity")?
        .set_health(0.0);
    player.set_pos(Vector3::new(0.5, 65.0, 0.5));
    player.move_by_shulker(&player, Vector3::new(0.1, 0.0, 0.0));
    assert!(player.on_ground.load(std::sync::atomic::Ordering::Relaxed));
    player
        .on_ground
        .store(false, std::sync::atomic::Ordering::Relaxed);
    player.move_by_shulker(&player, Vector3::new(0.1, 0.0, 0.0));
    assert!(!player.on_ground.load(std::sync::atomic::Ordering::Relaxed));
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn vertical_shell_displacement_lands_on_entities_without_a_supporting_block() -> TestResult {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let shulker = puffkin_mobs::mob::shulker::ShulkerEntity::new(Entity::new(
        world.clone(),
        Vector3::new(0.5, 64.0, 0.5),
        &EntityType::SHULKER,
    ));
    world.spawn_entity(shulker);
    let player = Entity::new(
        world.clone(),
        Vector3::new(0.5, 65.25, 0.5),
        &EntityType::PLAYER,
    );
    player.move_by_shulker(&player, Vector3::new(0.0, -0.5, 0.0));
    assert_eq!(player.pos.load().y, 65.0);
    assert!(player.on_ground.load(std::sync::atomic::Ordering::Relaxed));
    assert!(player.supporting_block_pos.load().is_none());
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn special_sizes_match_vanilla() -> TestResult {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let at = |entity_type| Entity::new(world.clone(), Vector3::new(0.0, 64.0, 0.0), entity_type);

    // Interaction keeps its own size when moved
    let interaction = InteractionEntity::new(at(&EntityType::INTERACTION));
    interaction.set_width(2.0);
    interaction.set_height(3.0);
    interaction.entity.set_pos(Vector3::new(10.0, 70.0, 0.0));
    let aabb = interaction.entity.bounding_box.load();
    assert!(close(aabb.min.x, 9.0) && close(aabb.max.y, 73.0));

    // Small stand 0.25 x 0.9875, marker 0 x 0
    let stand = ArmorStandEntity::new(at(&EntityType::ARMOR_STAND));
    stand.set_small(true);
    let size = stand.get_entity().entity_dimension.load();
    assert!(close(f64::from(size.width), 0.25) && close(f64::from(size.height), 0.9875));
    stand.set_marker(true);
    let aabb = stand.get_entity().bounding_box.load();
    assert!(close(aabb.max.y, aabb.min.y) && close(aabb.max.x, aabb.min.x));

    // Warden 1 high while emerging, 2.9 again after
    let warden = WardenEntity::new(at(&EntityType::WARDEN));
    let entity = &warden.mob_entity.living_entity.entity;
    entity.set_pose(EntityPose::Emerging);
    assert!(close(f64::from(entity.entity_dimension.load().height), 1.0));
    entity.set_pose(EntityPose::Standing);
    assert!(close(f64::from(entity.entity_dimension.load().height), 2.9));

    // Sniffer 1.35 high while digging
    let sniffer = SnifferEntity::new(at(&EntityType::SNIFFER));
    sniffer.set_state(SnifferState::Digging);
    let entity = &sniffer.mob_entity.living_entity.entity;
    assert!(close(
        f64::from(entity.entity_dimension.load().height),
        1.35
    ));
    sniffer.set_state(SnifferState::Idling);
    assert!(close(
        f64::from(entity.entity_dimension.load().height),
        1.75
    ));

    // Wind charge box starts 0.15 below its position
    let charge = at(&EntityType::WIND_CHARGE);
    assert!(close(charge.bounding_box.load().min.y, 63.85));

    world.level.shutdown().await;
    Ok(())
}
