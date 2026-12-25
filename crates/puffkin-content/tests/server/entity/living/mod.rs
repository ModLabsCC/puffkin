mod ai_step_tests;
mod player_wall_tests;

use puffkin_core::entity::attributes::{Modifier, ModifierOperation};
use puffkin_core::entity::{Entity, EntityBase};
use puffkin_data::attributes::Attributes;
use puffkin_data::data_component_impl::EquipmentSlot;
use puffkin_data::entity::EntityType;
use puffkin_data::item_stack::ItemStack;
use puffkin_util::math::vector3::Vector3;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;

#[tokio::test]
async fn mounted_shulker_scale_relocates_until_rider_position_is_restored()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::test_support::world;
    use puffkin_mobs::mob::shulker::ShulkerEntity;
    use puffkin_mobs::passive::cow::CowEntity;
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let seat = Vector3::new(0.5, 64.25, 0.5);
    let shulker = ShulkerEntity::new(Entity::new(world.clone(), seat, &EntityType::SHULKER));
    world.spawn_entity(shulker.clone());
    let vehicle = Arc::new(Entity::new(world.clone(), seat, &EntityType::COW));
    world.spawn_entity(vehicle.clone());
    vehicle.add_passenger_silently(vehicle.clone(), shulker.clone());
    let living = shulker.get_living_entity().ok_or("missing living entity")?;
    living.entity.set_pos(seat);
    living.entity.first_tick.store(false, Relaxed);
    living.update_attribute(&Attributes::SCALE, |attribute| {
        attribute.base_value = 2.0;
        attribute.mark_dirty();
    });
    living.update_scale();
    assert!(living.entity.pos.load().y < seat.y);
    puffkin_core::entity::position_rider(vehicle.as_ref(), shulker.as_ref());
    let restored = living.entity.pos.load();
    puffkin_core::entity::position_rider(vehicle.as_ref(), shulker.as_ref());
    assert_eq!(living.entity.pos.load(), restored);
    assert_eq!(living.entity.entity_dimension.load().width, 2.0);
    assert_eq!(living.entity.bounding_box.load().max.y, restored.y + 2.0);

    living.update_attribute(&Attributes::SCALE, |attribute| {
        attribute.base_value = 10.0;
        attribute.mark_dirty();
    });
    living.update_scale();
    assert_eq!(living.entity.entity_dimension.load().width, 3.0);
    assert_eq!(
        living.entity.bounding_box.load().max.x - living.entity.bounding_box.load().min.x,
        3.0
    );

    let cow = CowEntity::new(Entity::new(
        world.clone(),
        Vector3::new(10.5, 64.0, 0.5),
        &EntityType::COW,
    ));
    world.spawn_entity(cow.clone());
    let living = cow.get_living_entity().ok_or("missing living entity")?;
    living.entity.first_tick.store(false, Relaxed);
    living.update_attribute(&Attributes::SCALE, |attribute| {
        attribute.base_value = 2.0;
        attribute.mark_dirty();
    });
    living.update_scale();
    assert!(living.entity.pos.load().y < 64.0);
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn equipment_change_preserves_effect_attribute_modifiers()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::test_support::world;
    use puffkin_core::entity::EntityBase;
    use puffkin_data::item::Item;
    use puffkin_mobs::passive::cow::CowEntity;

    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let cow = CowEntity::new(Entity::new(
        world.clone(),
        Vector3::new(0.5, 64.0, 0.5),
        &EntityType::COW,
    ));
    let living = cow.get_living_entity().ok_or("missing living entity")?;
    living.update_attribute(&Attributes::ATTACK_DAMAGE, |instance| {
        instance.add_or_replace_modifier(Modifier {
            id: "test:strength".to_string(),
            amount: 3.0,
            operation: ModifierOperation::Add,
        });
    });

    living.send_equipment_changes(&[(
        EquipmentSlot::MAIN_HAND,
        ItemStack::new(1, &Item::DIAMOND_SWORD),
    )]);

    let (keeps_effect, keeps_item_damage, keeps_item_speed) = {
        let attributes = living
            .attributes
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let attack_damage = attributes
            .get(&Attributes::ATTACK_DAMAGE.id)
            .ok_or("missing attack damage attribute")?;
        let attack_speed = attributes
            .get(&Attributes::ATTACK_SPEED.id)
            .ok_or("missing attack speed attribute")?;
        (
            attack_damage
                .modifiers
                .iter()
                .any(|modifier| modifier.id == "test:strength"),
            attack_damage
                .modifiers
                .iter()
                .any(|modifier| modifier.id == "minecraft:base_attack_damage"),
            attack_speed
                .modifiers
                .iter()
                .any(|modifier| modifier.id == "minecraft:base_attack_speed"),
        )
    };
    assert!(keeps_effect);
    assert!(keeps_item_damage);
    assert!(keeps_item_speed);
    world.level.shutdown().await;
    Ok(())
}
