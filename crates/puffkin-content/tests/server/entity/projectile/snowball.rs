use crate::test_support::world;
use puffkin_core::entity::projectile::ProjectileHit;
use puffkin_core::entity::projectile::snowball::SnowballEntity;
use puffkin_core::entity::{Entity, EntityBase};
use puffkin_data::damage::DamageType;
use puffkin_data::entity::EntityType;
use puffkin_mobs::mob::blaze::BlazeEntity;
use puffkin_mobs::passive::snow_golem::SnowGolemEntity;
use puffkin_util::math::vector3::Vector3;

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[tokio::test]
async fn snowball_damage_records_the_golem_as_attacker() -> TestResult {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let owner = SnowGolemEntity::new(Entity::new(
        world.clone(),
        Vector3::new(0.5, 64.0, 0.5),
        &EntityType::SNOW_GOLEM,
    ));
    world.spawn_entity(owner.clone());
    let target = BlazeEntity::new(Entity::new(
        world.clone(),
        Vector3::new(4.5, 64.0, 0.5),
        &EntityType::BLAZE,
    ));
    let snowball = SnowballEntity::new_shot(
        Entity::new(world.clone(), Vector3::default(), &EntityType::SNOWBALL),
        owner.get_entity(),
    );
    snowball.on_hit(ProjectileHit::Entity {
        entity: target.clone(),
        hit_pos: target.get_entity().pos.load(),
        normal: Vector3::new(-1.0, 0.0, 0.0),
    });
    assert_eq!(
        target.entity.living_entity.get_last_damage_source(),
        Some((DamageType::THROWN, owner.get_entity().entity_id))
    );
    world.level.shutdown().await;
    Ok(())
}
