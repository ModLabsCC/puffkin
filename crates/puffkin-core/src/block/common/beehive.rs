//! Hive rules that the world and the block entity share with the block.

use crate::block::entities::BlockEntity;
use crate::block::entities::beehive::BeehiveBlockEntity;
use crate::entity::EntityBase;
use crate::entity::passive::bee::BeeEntity;
use crate::entity::player::Player;
use crate::plugin::api::events::entity::entity_target::TargetReason;
use crate::world::World;
use puffkin_data::block_properties::BeeNestLikeProperties;
use puffkin_data::data_component_impl::BlockStateImpl;
use puffkin_data::entity::EntityType;
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::tag::{self, Taggable};
use puffkin_data::{Block, BlockStateId};
use puffkin_util::math::boundingbox::BoundingBox;
use puffkin_util::math::position::BlockPos;
use std::borrow::Cow;
use std::sync::Arc;

pub fn set_honey_level_component(stack: &mut ItemStack, honey_level: u8) {
    stack.set_data_component(BlockStateImpl {
        properties: Cow::Owned(vec![(
            Cow::Borrowed("honey_level"),
            Cow::Owned(honey_level.to_string()),
        )]),
    });
}

pub fn creative_drop_stack(
    world: &World,
    position: &BlockPos,
    broken_block: &Block,
    state_id: BlockStateId,
) -> Option<ItemStack> {
    if !broken_block.has_tag(&tag::Block::MINECRAFT_BEEHIVES)
        || !world.level_info.load().game_rules.block_drops
    {
        return None;
    }
    let entity = world.get_block_entity(position)?;
    let hive = entity.as_any().downcast_ref::<BeehiveBlockEntity>()?;
    let honey_level = BeeNestLikeProperties::from_state_id(state_id).honey_level;
    if hive.is_empty() && honey_level == 0 {
        return None;
    }
    let item = Item::from_id(broken_block.item_id)?;
    let mut stack = ItemStack::new(1, item);
    hive.collect_item_components(&mut stack);
    set_honey_level_component(&mut stack, honey_level);
    Some(stack)
}

pub fn anger_nearby_bees(world: &World, pos: &BlockPos) {
    let min = pos.to_f64();
    let search_box = BoundingBox::new(min, min.add_raw(1.0, 1.0, 1.0)).expand(8.0, 6.0, 8.0);
    let players = world.get_players_at_box(&search_box);
    if players.is_empty() {
        return;
    }

    for entity in world.get_entities_at_box(&search_box) {
        let Some(mob) = entity.get_mob() else {
            continue;
        };
        if mob.cast_any().downcast_ref::<BeeEntity>().is_none() {
            continue;
        }
        if mob.get_mob_entity().get_target().is_none() {
            let anger_target = players[world.random().next_index(players.len())].clone();
            mob.set_mob_target(
                Some(anger_target as Arc<dyn EntityBase>),
                TargetReason::Angry,
            );
        }
    }
}

// Vanilla evacuates the hive in getDrops. Puffkin must do this before committing
// removal so a cancelled spawn leaves the remaining occupants in a live hive.
pub fn evacuate_for_drop(
    world: &Arc<World>,
    pos: &BlockPos,
    state: BlockStateId,
    source: Option<&dyn EntityBase>,
    player: Option<&Arc<Player>>,
) -> bool {
    if (player.is_some() || source.is_some_and(releases_bees_on_drop))
        && Block::from_state_id(state).has_tag(&tag::Block::MINECRAFT_BEEHIVES)
        && let Some(entity) = world.get_block_entity(pos)
        && let Some(hive) = entity.as_any().downcast_ref::<BeehiveBlockEntity>()
    {
        hive.empty_all_living_from_hive(world, state, player);
        return !hive.has_living_occupants()
            && world.get_block_state_id(pos) == state
            && world
                .get_live_block_entity(pos)
                .is_some_and(|current| Arc::ptr_eq(&current, &entity));
    }
    true
}

pub fn releases_bees_when_mined(block: &Block, tool: &ItemStack) -> bool {
    block.has_tag(&tag::Block::MINECRAFT_BEEHIVES)
        && !tool.has_enchantment_tag(&tag::Enchantment::MINECRAFT_PREVENTS_BEE_SPAWNS_WHEN_MINING)
}

pub fn releases_bees_on_drop(source: &dyn EntityBase) -> bool {
    let entity_type = source.get_entity().entity_type;
    entity_type == &EntityType::TNT
        || entity_type == &EntityType::CREEPER
        || entity_type == &EntityType::WITHER_SKULL
        || entity_type == &EntityType::WITHER
        || entity_type == &EntityType::TNT_MINECART
}
