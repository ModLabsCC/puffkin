use crate::test_support::world;
use puffkin_core::entity::breath::{DROWNING_DAMAGE, MAX_AIR};
use puffkin_core::entity::passive::abstract_fish::AbstractFish;
use puffkin_core::entity::{Entity, EntityBase};
use puffkin_data::damage::DamageType;
use puffkin_data::entity::EntityType;
use puffkin_mobs::passive::cod::CodEntity;
use puffkin_util::math::vector3::Vector3;
use std::sync::atomic::Ordering::Relaxed;

#[tokio::test]
async fn fish_keep_the_drowning_rule() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let cod = CodEntity::new(Entity::new(
        world.clone(),
        Vector3::new(0.0, 64.0, 0.0),
        &EntityType::COD,
    ));
    let entity = cod.get_entity();
    let living = &cod.mob_entity.living_entity;

    cod.fish_base_tick(cod.as_ref());
    let on_land = entity.air_supply.load(Relaxed);
    entity.air_supply.store(-19, Relaxed);
    cod.fish_base_tick(cod.as_ref());
    let dried_out = (
        entity.air_supply.load(Relaxed),
        living.get_last_damage_source(),
    );
    entity.touching_water.store(true, Relaxed);
    cod.fish_base_tick(cod.as_ref());
    let in_water = entity.air_supply.load(Relaxed);
    world.level.shutdown().await;

    assert_eq!(on_land, MAX_AIR - 1);
    assert_eq!(dried_out, (0, Some((DamageType::DROWN, 0))));
    assert_eq!(in_water, MAX_AIR);
    assert!((living.last_damage_taken.load() - DROWNING_DAMAGE).abs() < 1e-6);
    Ok(())
}
