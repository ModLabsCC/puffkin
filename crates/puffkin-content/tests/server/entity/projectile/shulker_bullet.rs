use crate::test_support::world;
use puffkin_core::entity::projectile::shulker_bullet::{DIR_NONE, DIR_SOUTH, ShulkerBulletEntity};
use puffkin_core::entity::{Entity, EntityBase};
use puffkin_data::BlockDirection;
use puffkin_data::block_properties::Axis;
use puffkin_data::entity::EntityType;
use puffkin_mobs::passive::cow::CowEntity;
use puffkin_util::math::vector3::Vector3;
use std::sync::atomic::Ordering;

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[tokio::test]
async fn steering_uses_target_height_and_reports_the_retained_target() -> TestResult {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let position = Vector3::new(0.5, 64.0, 0.5);
    let owner = Entity::new(world.clone(), position, &EntityType::SHULKER);
    let target = CowEntity::new(Entity::new(world.clone(), position, &EntityType::COW));
    world.spawn_entity(target.clone());
    let bullet = ShulkerBulletEntity::new(&owner, target.get_entity(), Axis::Y);
    assert_eq!(bullet.current_dir.load(Ordering::Relaxed), DIR_NONE);
    assert_eq!(bullet.target_delta_y.load(), 0.15);
    assert_eq!(bullet.target_delta_x.load(), 0.0);
    assert!(
        puffkin_core::world::entity_islands::links_of(&bullet)
            .contains(&target.get_entity().entity_id)
    );
    target.get_entity().set_pos(Vector3::new(10.5, 64.0, 10.5));
    let shulker = puffkin_mobs::mob::shulker::ShulkerEntity::new(owner);
    shulker.set_attach_face(BlockDirection::East);
    let bullet = ShulkerBulletEntity::new(
        shulker.get_entity(),
        target.get_entity(),
        shulker.get_attach_face().to_axis(),
    );
    assert_eq!(bullet.current_dir.load(Ordering::Relaxed), DIR_SOUTH);
    assert_eq!(
        bullet.target().map(|entity| entity.get_entity().entity_id),
        Some(target.get_entity().entity_id),
    );
    world.level.shutdown().await;
    Ok(())
}
