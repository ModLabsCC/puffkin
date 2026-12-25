use crate::test_support::world;
use puffkin_core::entity::interaction::InteractionEntity;
use puffkin_core::entity::{Entity, EntityBase};
use puffkin_data::entity::EntityType;
use puffkin_mobs::passive::cow::CowEntity;
use puffkin_util::math::boundingbox::BoundingBox;
use puffkin_util::math::vector3::Vector3;
use std::sync::Arc;

fn ids(world: &puffkin_core::world::World, area: &BoundingBox) -> Vec<i32> {
    world
        .get_entities_at_box(area)
        .iter()
        .map(|entity| entity.get_entity().entity_id)
        .collect()
}

#[tokio::test]
async fn queries_follow_moves_resizes_and_registry_replacement()
-> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let body = CowEntity::new(Entity::new(
        world.clone(),
        Vector3::new(-4.7, 64.0, 0.0),
        &EntityType::COW,
    ));
    world.entities.store(Arc::new(vec![body.clone()]));
    let area = BoundingBox::new(
        Vector3::new(-4.2, 64.0, -0.1),
        Vector3::new(-4.1, 65.0, 0.1),
    );
    assert!(ids(&world, &area).is_empty());
    assert!(
        world
            .get_entity_by_uuid(body.get_entity().entity_uuid)
            .is_some()
    );
    // A bound change within the same grid cells still changes exact membership.
    body.get_entity().set_pos(Vector3::new(-4.6, 64.0, 0.0));
    assert_eq!(ids(&world, &area), [body.get_entity().entity_id]);
    body.get_entity().set_pos(Vector3::new(8.0, 64.0, 0.0));
    assert!(ids(&world, &area).is_empty());
    body.get_entity().bounding_box.store(BoundingBox::new(
        Vector3::new(-5.0, 64.0, -13.0),
        Vector3::new(21.0, 65.0, 13.0),
    ));
    assert_eq!(ids(&world, &area), [body.get_entity().entity_id]);
    body.get_entity()
        .set_pose(puffkin_data::entity::EntityPose::Dying);
    assert!(ids(&world, &area).is_empty());
    let replacement = InteractionEntity::new(Entity::new(
        world.clone(),
        Vector3::new(-4.0, 64.0, 0.0),
        &EntityType::INTERACTION,
    ));
    world.entities.store(Arc::new(vec![replacement.clone()]));
    assert_eq!(ids(&world, &area), [replacement.entity.entity_id]);
    assert!(
        world
            .get_entity_by_id(body.get_entity().entity_id)
            .is_none()
    );
    assert!(
        world
            .get_entity_by_uuid(body.get_entity().entity_uuid)
            .is_none()
    );
    assert!(
        world
            .get_entity_by_uuid(replacement.entity.entity_uuid)
            .is_some()
    );
    world.entities.store(Arc::new(Vec::new()));
    let removed = Arc::downgrade(&replacement);
    assert!(ids(&world, &area).is_empty());
    drop(replacement);
    assert!(removed.upgrade().is_none());
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn transferred_bounds_update_the_destination_index() -> Result<(), Box<dyn std::error::Error>>
{
    let source_folder = tempfile::tempdir()?;
    let destination_folder = tempfile::tempdir()?;
    let source = world(&source_folder);
    let destination = world(&destination_folder);
    let body = CowEntity::new(Entity::new(
        source.clone(),
        Vector3::new(1.0, 64.0, 0.0),
        &EntityType::COW,
    ));
    let area = BoundingBox::new(Vector3::new(0.0, 63.0, -1.0), Vector3::new(2.0, 66.0, 1.0));
    source.entities.store(Arc::new(vec![body.clone()]));
    assert_eq!(ids(&source, &area), [body.get_entity().entity_id]);
    source.entities.store(Arc::new(Vec::new()));
    body.get_entity().set_world(destination.clone());
    destination.entities.store(Arc::new(vec![body.clone()]));
    assert_eq!(ids(&destination, &area), [body.get_entity().entity_id]);
    body.get_entity().set_pos(Vector3::new(20.0, 64.0, 0.0));
    assert!(ids(&source, &area).is_empty());
    assert!(ids(&destination, &area).is_empty());
    assert_eq!(
        ids(&destination, &area.expand(20.0, 0.0, 0.0)),
        [body.get_entity().entity_id]
    );
    source.level.shutdown().await;
    destination.level.shutdown().await;
    Ok(())
}
