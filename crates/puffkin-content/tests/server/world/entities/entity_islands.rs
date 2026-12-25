use puffkin_config::world::EntityIslandsConfig;
use puffkin_core::entity::EntityBase;
use puffkin_core::world::entities::entity_islands::{EntityReach, TickReach, partition, resolve};
use puffkin_data::attributes::Attributes;
use puffkin_data::entity::EntityType;
use puffkin_util::math::boundingbox::BoundingBox;
use puffkin_util::math::vector3::Vector3;

#[expect(
    clippy::expect_used,
    reason = "Ordinary fixtures must fit the planning budget."
)]
fn islands(
    nodes: &[(i32, TickReach)],
    idle_entities: &[(i32, BoundingBox)],
    players: &[(i32, BoundingBox)],
) -> Vec<Vec<usize>> {
    partition(nodes, idle_entities, players)
        .expect("ordinary fixture exceeded the planning budget")
        .islands
}

fn cube(x: f64, size: f64) -> BoundingBox {
    BoundingBox::new(
        Vector3::new(x, 64.0, 0.0),
        Vector3::new(x + size, 64.0 + size, size),
    )
}

fn node(id: i32, x: f64, range: f64) -> (i32, TickReach) {
    let body = cube(x, 1.0);
    let area = body.expand(range, range, range);
    (
        id,
        TickReach {
            body,
            entities: area,
            players: area,
            block_reads: body,
            block_writes: None,
            global: false,
            links: Vec::new(),
        },
    )
}

#[tokio::test]
async fn unaudited_living_motion_joins_entities_at_the_destination()
-> Result<(), Box<dyn std::error::Error>> {
    use puffkin_core::entity::Entity;
    use puffkin_mobs::mob::zombie::zombie::ZombieEntity;

    let folder = tempfile::tempdir()?;
    let world = crate::test_support::world(&folder);
    let zombie = ZombieEntity::new(Entity::new(
        world.clone(),
        Vector3::new(0.0, 64.0, 0.0),
        &EntityType::ZOMBIE,
    ));
    assert!(zombie.audited_reach().is_none());
    let config = EntityIslandsConfig::default();
    for speed in [0.0, -96.0, 96.0] {
        zombie
            .get_entity()
            .velocity
            .store(Vector3::new(speed, 0.0, 0.0));
        let reaches = resolve(vec![EntityReach::of(zombie.as_ref(), &config)], &config)
            .ok_or("unexpected serial fallback")?;
        let nodes = [
            (zombie.get_entity().entity_id, reaches[0].clone()),
            node(-1, 96.0, 0.0),
            node(-2, -96.0, 0.0),
        ];
        if speed == 0.0 {
            assert_eq!(islands(&nodes, &[], &[]), [vec![0], vec![1], vec![2]]);
        } else {
            let destination = if speed > 0.0 { 1 } else { 2 };
            assert!(islands(&nodes, &[], &[])[0].contains(&destination));
        }
    }
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn large_follow_ranges_exhaust_planning_without_changing_attributes()
-> Result<(), Box<dyn std::error::Error>> {
    use puffkin_core::entity::{Entity, mob::Mob};
    use puffkin_mobs::mob::zombie::zombie::ZombieEntity;

    let folder = tempfile::tempdir()?;
    let world = crate::test_support::world(&folder);
    let zombie = ZombieEntity::new(Entity::new(
        world.clone(),
        Vector3::new(0.0, 64.0, 0.0),
        &EntityType::ZOMBIE,
    ));
    zombie
        .get_mob_entity()
        .living_entity
        .set_attribute_base(&Attributes::FOLLOW_RANGE, 1000.0);
    let config = EntityIslandsConfig::default();
    let reports = (0..16)
        .map(|_| EntityReach::of(zombie.as_ref(), &config))
        .collect();
    assert!(resolve(reports, &config).is_none());
    assert_eq!(
        zombie
            .get_mob_entity()
            .living_entity
            .get_attribute_value(&Attributes::FOLLOW_RANGE),
        1000.0
    );
    world.level.shutdown().await;
    Ok(())
}
