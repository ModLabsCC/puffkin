//! How piglins look at players.

use crate::entity::living::LivingEntity;
use puffkin_data::data_component_impl::EquipmentSlot;
use std::sync::Arc;

use puffkin_data::Block;
use puffkin_data::tag::{self, Taggable};

use crate::entity::{EntityBase, player::Player};
use crate::world::World;

const PLAYER_ANGER_RANGE: f64 = 16.0;

pub fn on_guarded_block_broken(world: &Arc<World>, block: &Block, cause: Option<&Arc<Player>>) {
    if let Some(player) = cause
        && block.has_tag(&tag::Block::MINECRAFT_GUARDED_BY_PIGLINS)
    {
        anger_nearby_piglins(world, player, false);
    }
}

/// Angers nearby idle piglins when a player opens or breaks guarded blocks or containers.
pub fn anger_nearby_piglins(
    world: &Arc<World>,
    player: &Player,
    only_if_they_see_the_player: bool,
) {
    let search = player.get_entity().bounding_box.load().expand(
        PLAYER_ANGER_RANGE,
        PLAYER_ANGER_RANGE,
        PLAYER_ANGER_RANGE,
    );
    let Some(player) = world.get_player_by_id(player.entity_id()) else {
        return;
    };
    let player: Arc<dyn EntityBase> = player;
    for candidate in world.get_entities_at_box(&search) {
        if let Some(mob) = candidate.get_mob() {
            mob.on_guarded_block_used(&player, only_if_they_see_the_player);
        }
    }
}

pub const SAFE_ARMOR_SLOTS: [EquipmentSlot; 4] = [
    EquipmentSlot::HEAD,
    EquipmentSlot::CHEST,
    EquipmentSlot::LEGS,
    EquipmentSlot::FEET,
];

#[must_use]
pub fn is_wearing_safe_armor(entity: &LivingEntity) -> bool {
    let guard = entity
        .entity_equipment
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    for slot in &SAFE_ARMOR_SLOTS {
        if let Some(stack) = guard.equipment.get(slot)
            && !stack.is_empty()
            && stack.item.has_tag(&tag::Item::MINECRAFT_PIGLIN_SAFE_ARMOR)
        {
            return true;
        }
    }
    false
}
