//! Powder snow rules for entities on top and inside.

use crate::entity::EntityBase;
use puffkin_data::data_component_impl::EquipmentSlot;
use puffkin_data::entity::EntityType;
use puffkin_data::item::Item;
use puffkin_data::tag::{self, Taggable};
use puffkin_util::math::boundingbox::BoundingBox;
use puffkin_util::math::position::BlockPos;

pub const FALLING_COLLISION_SHAPE: BoundingBox =
    BoundingBox::new_array([0.0, 0.0, 0.0], [1.0, 0.9, 1.0]);

pub const WALK_ON_EPSILON: f64 = 1.0e-7;

pub fn can_entity_walk_on_powder_snow(entity: &dyn EntityBase) -> bool {
    let base = entity.get_entity();
    if base
        .entity_type
        .has_tag(&tag::EntityType::MINECRAFT_POWDER_SNOW_WALKABLE_MOBS)
    {
        return true;
    }

    let Some(living) = entity.get_living_entity() else {
        return false;
    };

    living.entity_equipment.try_lock().is_ok_and(|equipment| {
        equipment
            .equipment
            .get(&EquipmentSlot::FEET)
            .is_some_and(|boots| boots.item.works_like(&Item::LEATHER_BOOTS))
    })
}

pub fn is_entity_above_block(entity: &crate::entity::Entity, position: &BlockPos) -> bool {
    let bb = entity.bounding_box.load();
    let block_top = f64::from(position.0.y) + 1.0;
    bb.min.y >= block_top - WALK_ON_EPSILON
}

pub fn collision_shape_for_entity(
    entity: &dyn EntityBase,
    position: &BlockPos,
) -> Option<BoundingBox> {
    let fall_distance = entity.get_entity().fall_distance.load();

    if fall_distance > 2.5 {
        return Some(FALLING_COLLISION_SHAPE);
    }

    let base = entity.get_entity();
    if base.entity_type == &EntityType::FALLING_BLOCK {
        return Some(BoundingBox::full_block());
    }

    if can_entity_walk_on_powder_snow(entity)
        && is_entity_above_block(base, position)
        && !base.is_sneaking()
    {
        return Some(BoundingBox::full_block());
    }

    None
}
