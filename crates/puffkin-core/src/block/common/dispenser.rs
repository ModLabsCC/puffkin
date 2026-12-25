//! Dispenser rules that spawners and vaults share with the block.

use crate::entity::Entity;
use crate::entity::item::ItemEntity;
use crate::world::World;
use puffkin_data::block_properties::Facing;
use puffkin_data::data_component_impl::DispenseBehaviorImpl;
use puffkin_data::dispense_behavior::{DEFAULT_PROJECTILE, ShootProjectile, shoot_projectile};
use puffkin_data::entity::EntityType;
use puffkin_data::item_stack::ItemStack;
use puffkin_util::math::vector3::Vector3;
use std::sync::Arc;

#[must_use]
pub const fn to_normal(facing: Facing) -> Vector3<f64> {
    match facing {
        Facing::North => Vector3::new(0., 0., -1.),
        Facing::East => Vector3::new(1., 0., 0.),
        Facing::South => Vector3::new(0., 0., 1.),
        Facing::West => Vector3::new(-1., 0., 0.),
        Facing::Up => Vector3::new(0., 1., 0.),
        Facing::Down => Vector3::new(0., -1., 0.),
    }
}

#[must_use]
pub fn shoot_config(item: &ItemStack) -> &'static ShootProjectile {
    item.get_data_component::<DispenseBehaviorImpl>()
        .and_then(|behavior| shoot_projectile(&behavior.behavior))
        .unwrap_or(&DEFAULT_PROJECTILE)
}

pub fn spawn_item(
    world: &Arc<World>,
    stack: ItemStack,
    accuracy: f64,
    direction: Facing,
    mut position: Vector3<f64>,
    pickup_delay: u8,
    can_spawn: impl FnOnce(&Entity, &ItemStack) -> bool,
) -> bool {
    let facing = to_normal(direction);
    let deviation = 0.017_227_5 * accuracy;
    position.y -= match direction {
        Facing::Up | Facing::Down => 0.125,
        _ => 0.15625,
    };

    let entity = Entity::new(world.clone(), position, &EntityType::ITEM);
    if !can_spawn(&entity, &stack) {
        return false;
    }
    let random = world.random();
    let rd = random.next_f64() * 0.1 + 0.2;

    let velocity = Vector3::new(
        random.next_triangular(facing.x * rd, deviation),
        random.next_triangular(0.2, deviation),
        random.next_triangular(facing.z * rd, deviation),
    );

    let item_entity = Arc::new(ItemEntity::new_with_velocity(
        entity,
        stack,
        velocity,
        pickup_delay,
    ));
    world.spawn_entity(item_entity)
}
