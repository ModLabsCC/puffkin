use puffkin_data::{
    Block, BlockDirection, BlockState, BlockStateId, Enchantment,
    block_properties::CampfireLikeProperties,
    damage::DamageType,
    data_component_impl::EquipmentSlot,
    effect::StatusEffect,
    game_event::GameEvent,
    recipes::{CookingRecipeKind, get_cooking_recipe_with_ingredient},
    tag::{self, Taggable},
    world::WorldEvent,
};
use puffkin_macros::puffkin_block_from_tag;

use puffkin_core::block::entities::campfire::CampfireBlockEntity;
use puffkin_core::entity::projectile::may_interact;
use puffkin_core::{
    block::{
        BlockBehaviour, BlockIsReplacing, GetStateForNeighborUpdateArgs, OnEntityCollisionArgs,
        OnPlaceArgs, OnProjectileHitArgs, PathComputationType, UseWithItemArgs,
        registry::BlockActionResult,
    },
    entity::EntityBase,
};
use puffkin_world::world::BlockFlags;

#[puffkin_block_from_tag("minecraft:campfires")]
pub struct CampfireBlock;

impl BlockBehaviour for CampfireBlock {
    fn use_with_item(&self, args: UseWithItemArgs<'_>) -> BlockActionResult {
        if let Some(block_entity) = args.world.get_block_entity(args.position)
            && let Some(campfire) = block_entity.as_any().downcast_ref::<CampfireBlockEntity>()
            && let Some(recipe) = get_cooking_recipe_with_ingredient(
                args.item_stack.item,
                CookingRecipeKind::CampfireCooking,
            )
        {
            for slot in 0..CampfireBlockEntity::SLOT_COUNT {
                let mut stored = campfire.items[slot]
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if !stored.is_empty() {
                    continue;
                }

                *stored = args
                    .item_stack
                    .split_unless_creative(args.player.gamemode.load(), 1);
                *campfire.cooking_times[slot]
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = 0;
                *campfire.cooking_total_times[slot]
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = recipe.cookingtime;
                drop(stored);

                args.player.increment_stat(
                    puffkin_data::statistic::StatisticCategory::Custom,
                    puffkin_data::statistic::CustomStatistic::InteractWithCampfire as i32,
                    1,
                );
                args.world.emit_game_event(
                    GameEvent::BlockChange.name(),
                    args.position.to_centered_f64(),
                );
                args.world.update_block_entity(&block_entity);
                return BlockActionResult::SuccessServer;
            }

            return BlockActionResult::Consume;
        }

        let state = args.world.get_block_state(args.position);
        let mut props = CampfireLikeProperties::from_state_id(state.id);
        if args
            .item_stack
            .item
            .has_tag(&tag::Item::MINECRAFT_DOUSES_CAMPFIRES)
            && props.lit
        {
            args.world
                .sync_world_event(WorldEvent::SoundExtinguishFire, *args.position, 0);
            args.world.emit_game_event(
                GameEvent::BlockChange.name(),
                args.position.to_centered_f64(),
            );
            props.lit = false;
            args.world.set_block_state(
                args.position,
                props.to_state_id(args.block),
                BlockFlags::NOTIFY_ALL,
            );
            args.player.damage_item_in_slot(args.equipment_slot, 1);
            return BlockActionResult::Success;
        }

        BlockActionResult::PassToDefaultBlockAction
    }

    fn on_entity_collision(&self, args: OnEntityCollisionArgs<'_>) {
        if CampfireLikeProperties::from_state_id(args.state.id).lit
            && let Some(living_entity) = args.entity.get_living_entity()
        {
            let has_frost_walker_enchantment = {
                let equipment = living_entity
                    .entity_equipment
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                equipment
                    .equipment
                    .get(&EquipmentSlot::FEET)
                    .is_some_and(|boots| {
                        boots.get_enchantment_level(&Enchantment::FROST_WALKER) != 0
                    })
            };
            let has_fire_res = living_entity
                .get_effect(&StatusEffect::FIRE_RESISTANCE)
                .is_some();
            if has_frost_walker_enchantment || has_fire_res {
                // Campfire damage is prevented by Frost Walker boots or fire resistance.
                return;
            }
            let damage_amount = if args.block == &Block::SOUL_CAMPFIRE {
                2.0
            } else {
                1.0
            };
            args.entity
                .damage(args.entity, damage_amount, DamageType::CAMPFIRE);
        }
    }

    fn on_projectile_hit(&self, args: OnProjectileHitArgs<'_>) {
        let props = CampfireLikeProperties::from_state_id(args.state.id);
        if !args.projectile.is_on_fire()
            || !may_interact(args.projectile, args.world, args.position)
            || props.lit
            || props.waterlogged
        {
            return;
        }

        let mut lit_props = props;
        lit_props.lit = true;
        args.world.set_block_state(
            args.position,
            lit_props.to_state_id(args.block),
            BlockFlags::NOTIFY_ALL,
        );
    }

    fn on_place(&self, args: OnPlaceArgs<'_>) -> BlockStateId {
        let is_replacing_water = matches!(args.replacing, BlockIsReplacing::Water(_));
        let mut props = CampfireLikeProperties::from_state_id(args.block.default_state.id);
        props.waterlogged = is_replacing_water;
        props.signal_fire = is_signal_fire_base_block(args.world.get_block(&args.position.down()));
        props.lit = !is_replacing_water;
        props.facing = args.player.get_entity().get_horizontal_facing();
        props.to_state_id(args.block)
    }

    fn get_state_for_neighbor_update(
        &self,
        args: GetStateForNeighborUpdateArgs<'_>,
    ) -> BlockStateId {
        let mut props = CampfireLikeProperties::from_state_id(args.state_id);
        if args.direction == BlockDirection::Down {
            props.signal_fire =
                is_signal_fire_base_block(args.world.get_block(args.neighbor_position));
        }

        props.to_state_id(args.block)
    }

    fn is_pathfindable(&self, _state: &BlockState, _computation_type: PathComputationType) -> bool {
        false
    }
}

fn is_signal_fire_base_block(block: &Block) -> bool {
    block == &Block::HAY_BLOCK
}
