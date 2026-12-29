use puffkin_config::world::EntityIslandsConfig;
use puffkin_core::entity::EntityBase;
use puffkin_core::world::entities::entity_islands::{EntityReach, TickReach, resolve};
use puffkin_core::world::entities::tick_graph::{Buffers, TickGraph};
use puffkin_data::attributes::Attributes;
use puffkin_data::entity::EntityType;
use puffkin_util::math::boundingbox::BoundingBox;
use puffkin_util::math::vector3::Vector3;

fn cube(x: f64, size: f64) -> BoundingBox {
    BoundingBox::new(
        Vector3::new(x, 64.0, 0.0),
        Vector3::new(x + size, 64.0 + size, size),
    )
}

fn bystander(x: f64) -> TickReach {
    let body = cube(x, 1.0);
    TickReach {
        entity_type: Some(&EntityType::PIG),
        body,
        entities: body,
        only_pushes: false,
        searches: Vec::new(),
        players: body,
        visible_players: body,
        block_reads: body,
        block_writes: None,
        global: false,
        links: Vec::new(),
        watched: Vec::new(),
    }
}

#[tokio::test]
async fn unaudited_living_motion_joins_entities_at_the_destination()
-> Result<(), Box<dyn std::error::Error>> {
    use puffkin_core::entity::Entity;
    use puffkin_mobs::mob::blaze::BlazeEntity;

    let folder = tempfile::tempdir()?;
    let world = crate::test_support::world(&folder);
    let blaze = BlazeEntity::new(Entity::new(
        world.clone(),
        Vector3::new(0.0, 64.0, 0.0),
        &EntityType::BLAZE,
    ));
    assert!(blaze.audited_reach().is_none());
    let config = EntityIslandsConfig::default();
    for speed in [0.0, -96.0, 96.0] {
        blaze
            .get_entity()
            .velocity
            .store(Vector3::new(speed, 0.0, 0.0));
        let mut reaches = resolve(vec![EntityReach::of(blaze.as_ref(), &config)], &config)
            .ok_or("unexpected serial fallback")?;
        reaches.extend([bystander(96.0), bystander(-96.0)]);
        let ids = [blaze.get_entity().entity_id, -1, -2];
        let mut buffers = Buffers::default();
        let graph = TickGraph::new(&ids, &reaches, &[], &[], &[], &mut buffers)
            .ok_or("unexpected serial fallback")?;
        if speed == 0.0 {
            assert_eq!(graph.longest_chain(), 1);
        } else {
            let destination = if speed > 0.0 { 1 } else { 2 };
            assert!(graph.is_ordered(0, destination));
        }
    }
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn large_follow_ranges_order_everybody_in_them() -> Result<(), Box<dyn std::error::Error>> {
    use puffkin_core::entity::{Entity, mob::Mob};
    use puffkin_mobs::mob::blaze::BlazeEntity;

    let folder = tempfile::tempdir()?;
    let world = crate::test_support::world(&folder);
    let blaze = BlazeEntity::new(Entity::new(
        world.clone(),
        Vector3::new(0.0, 64.0, 0.0),
        &EntityType::BLAZE,
    ));
    blaze
        .get_mob_entity()
        .living_entity
        .set_attribute_base(&Attributes::FOLLOW_RANGE, 1000.0);
    let config = EntityIslandsConfig::default();
    let mut reaches = resolve(vec![EntityReach::of(blaze.as_ref(), &config)], &config)
        .ok_or("unexpected serial fallback")?;
    reaches.extend([bystander(900.0), bystander(2000.0)]);
    let mut buffers = Buffers::default();
    let graph = TickGraph::new(
        &[blaze.get_entity().entity_id, -1, -2],
        &reaches,
        &[],
        &[],
        &[],
        &mut buffers,
    )
    .ok_or("unexpected serial fallback")?;
    assert!(graph.is_ordered(0, 1));
    assert!(!graph.is_ordered(0, 2));
    world.level.shutdown().await;
    Ok(())
}
