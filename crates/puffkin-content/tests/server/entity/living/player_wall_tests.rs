use crate::test_support::world;
use puffkin_core::entity::Entity;
use puffkin_data::entity::EntityType;
use puffkin_util::math::vector3::Vector3;

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[tokio::test]
async fn resistance_caps_at_level_five_instead_of_overflowing() -> TestResult {
    use puffkin_data::{damage::DamageType, effect::StatusEffect, potion::Effect};
    use puffkin_mobs::mob::bat::BatEntity;

    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let bat = BatEntity::new(Entity::new(
        world.clone(),
        Vector3::new(0.0, 64.0, 0.0),
        &EntityType::BAT,
    ));
    let living = &bat.mob_entity.living_entity;

    // Each level is stronger than the last, so every `add_effect` replaces the previous one.
    let mut after_resistance = Vec::new();
    for amplifier in [0, 1, 3, 4, 5, 50, 255] {
        living.add_effect(Effect {
            effect_type: &StatusEffect::RESISTANCE,
            duration: 600,
            amplifier,
            ambient: false,
            show_particles: false,
            show_icon: false,
            blend: false,
        });
        after_resistance.push(living.get_damage_after_magic_absorb(
            10.0,
            &DamageType::MOB_ATTACK,
            bat.as_ref(),
            None,
            None,
        ));
    }
    world.level.shutdown().await;

    assert_eq!(after_resistance, [8.0, 6.0, 2.0, 0.0, 0.0, 0.0, 0.0]);
    Ok(())
}
