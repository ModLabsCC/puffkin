use std::sync::Arc;

use crate::enchantment::effects::{DamageEntity, EnchantmentEntityEffectExt};
use crate::entity::attributes::{Modifier, ModifierOperation, send_attribute_updates_for_living};
use crate::entity::living::{LivingEntity, attribute_modifier_slot_matches};
use crate::entity::player::Player;
use crate::entity::projectile::arrow::ArrowEntity;
use crate::entity::{Entity, EntityBase};
use crate::world::World;
use crate::world::loot::{LootContextParameters, level_random};
use puffkin_data::damage::DamageType;
use puffkin_data::data_component_impl::{EnchantmentsImpl, EquipmentSlot, Operation};
use puffkin_data::enchantment::{
    ConditionalEffect, Enchantment, EnchantmentEffects, EnchantmentEntityEffect, EnchantmentTarget,
    EnchantmentValueEffect, LevelBasedValue,
};
use puffkin_data::item_stack::ItemStack;
use puffkin_data::tag::{Tag, Taggable};
use puffkin_inventory::Inventory;
use puffkin_util::loot_table::LootCondition;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
use puffkin_util::random::RandomSource;

pub type ActiveLocationEffectKey = (EquipmentSlot, u8, usize);

/// Data-driven helper for enchantment effects matching vanilla `EnchantmentHelper`.
pub struct EnchantmentHelper;

impl EnchantmentHelper {
    /// Returns the highest level on equipment slots allowed by the enchantment.
    #[must_use]
    pub fn get_enchantment_level(
        enchantment: &'static Enchantment,
        caller: &dyn crate::entity::EntityBase,
    ) -> i32 {
        use crate::entity::living::attribute_modifier_slot_matches;
        use puffkin_data::data_component_impl::EquipmentSlot;
        use puffkin_inventory::Inventory;
        let Some(living) = caller.get_living_entity() else {
            return 0;
        };
        let level = |slot: &EquipmentSlot, stack: &ItemStack| {
            if !stack.is_empty()
                && enchantment
                    .slots
                    .iter()
                    .any(|group| attribute_modifier_slot_matches(group, slot))
            {
                stack.get_enchantment_level(enchantment)
            } else {
                0
            }
        };
        caller.get_player().map_or_else(
            || {
                living
                    .entity_equipment
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .equipment
                    .iter()
                    .map(|(slot, stack)| level(slot, stack))
                    .max()
                    .unwrap_or(0)
            },
            |player| {
                let main_hand = level(&EquipmentSlot::MAIN_HAND, &living.held_item(caller));
                player
                    .inventory
                    .equipment_slots
                    .iter()
                    .map(|(index, slot)| level(slot, &player.inventory.get_stack(*index)))
                    .max()
                    .unwrap_or(0)
                    .max(main_hand)
            },
        )
    }

    /// Iterates through enchantments on an item stack, matching vanilla `runIterationOnItem`.
    pub fn run_iteration_on_item<F>(item_stack: &ItemStack, mut visitor: F)
    where
        F: FnMut(&'static Enchantment, i32),
    {
        if let Some(enchantments) = item_stack.get_data_component::<EnchantmentsImpl>() {
            for (enchantment, level) in enchantments.enchantment.iter() {
                visitor(enchantment, *level);
            }
        }
    }

    /// Iterates through the enchantments that work in the slot their item is in, matching vanilla
    /// `runIterationOnEquipment`.
    fn run_iteration_on_equipment(
        living: &LivingEntity,
        player: Option<&Player>,
        mut visitor: impl FnMut(&'static Enchantment, i32, &EquipmentSlot),
    ) {
        for (slot, stack) in Self::enchanted_stacks(living, player) {
            Self::run_iteration_on_item(&stack, |enchantment, level| {
                if Self::works_in(enchantment, &slot) {
                    visitor(enchantment, level, &slot);
                }
            });
        }
    }

    fn works_in(enchantment: &Enchantment, slot: &EquipmentSlot) -> bool {
        enchantment
            .slots
            .iter()
            .any(|group| attribute_modifier_slot_matches(group, slot))
    }

    /// Changes `value` by the effects that `effects` picks from the enchantments on `stack`.
    #[must_use]
    pub fn modify_value(
        stack: &ItemStack,
        value: f32,
        params: &LootContextParameters<'_>,
        effects: impl Fn(
            &'static EnchantmentEffects,
        ) -> &'static [ConditionalEffect<EnchantmentValueEffect>],
    ) -> f32 {
        let mut value = value;
        Self::run_iteration_on_item(stack, |enchantment, level| {
            value = Self::apply_value_effects(effects(&enchantment.effects), level, value, params);
        });
        value
    }

    /// [`Self::modify_value`] with the enchantments on everything `holder` wears and holds.
    #[must_use]
    pub fn modify_value_by_equipment(
        holder: &dyn EntityBase,
        value: f32,
        params: &LootContextParameters<'_>,
        effects: impl Fn(
            &'static EnchantmentEffects,
        ) -> &'static [ConditionalEffect<EnchantmentValueEffect>],
    ) -> f32 {
        let mut value = value;
        if let Some(living) = holder.get_living_entity() {
            Self::run_iteration_on_equipment(
                living,
                holder.get_player(),
                |enchantment, level, _| {
                    value = Self::apply_value_effects(
                        effects(&enchantment.effects),
                        level,
                        value,
                        params,
                    );
                },
            );
        }
        value
    }

    fn apply_value_effects(
        effects: &[ConditionalEffect<EnchantmentValueEffect>],
        level: i32,
        value: f32,
        params: &LootContextParameters<'_>,
    ) -> f32 {
        effects.iter().fold(value, |value, effect| {
            if Self::requirements_match(effect.requirements, params, level) {
                Self::process_value(&effect.effect, level, value, params)
            } else {
                value
            }
        })
    }

    /// Vanilla rolls with the entity the effect is about, or else with the level.
    fn process_value(
        effect: &EnchantmentValueEffect,
        level: i32,
        value: f32,
        params: &LootContextParameters<'_>,
    ) -> f32 {
        let roll = |random: &RandomSource| effect.process(level, value, random);
        params.this_entity.map_or_else(
            || roll(&level_random(params)),
            |entity| roll(&entity.get_entity().random),
        )
    }

    /// Whether an enchantment on the victim keeps the damage in `params` off it.
    #[must_use]
    pub fn is_immune_to_damage(
        victim: &dyn EntityBase,
        params: &LootContextParameters<'_>,
    ) -> bool {
        let mut immune = false;
        if let Some(living) = victim.get_living_entity() {
            Self::run_iteration_on_equipment(
                living,
                victim.get_player(),
                |enchantment, level, _| {
                    immune = immune
                        || enchantment.effects.damage_immunity.iter().any(|effect| {
                            Self::requirements_match(effect.requirements, params, level)
                        });
                },
            );
        }
        immune
    }

    /// The chance of a mob to drop a piece of its equipment when `attacker` killed it with the
    /// blow in `params`.
    #[must_use]
    pub fn equipment_drop_chance(
        attacker: &dyn EntityBase,
        params: &LootContextParameters<'_>,
        chance: f32,
    ) -> f32 {
        let Some(living) = attacker.get_living_entity() else {
            return chance;
        };
        // Vanilla hands the attacker over in place of the victim.
        let params = LootContextParameters {
            this_entity: Some(attacker),
            position: Some(attacker.get_entity().pos.load()),
            ..params.clone()
        };
        let mut chance = chance;
        for enchanted in [EnchantmentTarget::Victim, EnchantmentTarget::Attacker] {
            Self::run_iteration_on_equipment(
                living,
                attacker.get_player(),
                |enchantment, level, _| {
                    for effect in enchantment.effects.equipment_drops {
                        if effect.enchanted == Some(enchanted)
                            && Self::requirements_match(effect.requirements, &params, level)
                        {
                            chance = Self::process_value(&effect.effect, level, chance, &params);
                        }
                    }
                },
            );
        }
        chance
    }

    /// Whether any enchantment on the item is in `tag`.
    #[must_use]
    pub fn has_tag(item_stack: &ItemStack, tag: &'static Tag) -> bool {
        let mut found = false;
        Self::run_iteration_on_item(item_stack, |enchantment, _| {
            found |= enchantment.has_tag(tag);
        });
        found
    }

    /// Applies projectile-spawned enchantment effects (e.g. Flame ignites the projectile for 100s).
    pub fn on_projectile_spawned(
        weapon: &ItemStack,
        projectile_entity: &Entity,
        arrow: Option<&ArrowEntity>,
    ) {
        let world = projectile_entity.world.load_full();
        let params = LootContextParameters::for_entity(&world, projectile_entity);
        Self::run_iteration_on_item(weapon, |enchantment, level| {
            for conditional_effect in enchantment.effects.projectile_spawned {
                if !Self::requirements_match(conditional_effect.requirements, &params, level) {
                    continue;
                }
                conditional_effect.effect.apply(
                    &world,
                    level,
                    None,
                    Some(projectile_entity),
                    projectile_entity.pos.load(),
                );
                if let EnchantmentEntityEffect::Ignite { .. } = &conditional_effect.effect
                    && let Some(arrow) = arrow
                {
                    arrow.set_flame(true);
                }
            }
        });
    }

    /// Applies the post-attack enchantment effects of the victim's equipment and the attacker's
    /// weapon, mirroring vanilla `doPostAttackEffectsWithItemSource`.
    pub fn on_post_attack(
        attacker: &dyn EntityBase,
        victim: &dyn EntityBase,
        weapon: &ItemStack,
        damage_type: DamageType,
    ) {
        let world = victim.get_entity().world.load_full();
        Self::apply_post_attack_effects(
            &world,
            victim,
            Some(weapon),
            Some(attacker),
            Some(attacker),
            damage_type,
        );
    }

    pub fn do_post_attack_effects(
        victim: &dyn EntityBase,
        attacker: Option<&dyn EntityBase>,
        direct_entity: Option<&dyn EntityBase>,
        damage_type: DamageType,
    ) {
        let weapon = attacker.and_then(|attacker| {
            attacker
                .get_living_entity()
                .map(|living| living.weapon_item(attacker))
        });
        Self::on_post_attack_with_item_source(
            victim,
            weapon.as_ref(),
            attacker,
            direct_entity,
            damage_type,
        );
    }

    pub fn on_post_attack_with_item_source(
        victim: &dyn EntityBase,
        weapon: Option<&ItemStack>,
        attacker: Option<&dyn EntityBase>,
        direct_entity: Option<&dyn EntityBase>,
        damage_type: DamageType,
    ) {
        let world = victim.get_entity().world.load_full();
        let weapon = weapon
            .filter(|_| attacker.is_some_and(|attacker| attacker.get_living_entity().is_some()));
        Self::apply_post_attack_effects(
            &world,
            victim,
            weapon,
            attacker,
            direct_entity,
            damage_type,
        );
    }

    fn enchanted_stacks(
        living: &LivingEntity,
        player: Option<&Player>,
    ) -> Vec<(EquipmentSlot, ItemStack)> {
        let mut stacks = Vec::new();
        Self::visit_equipped_stacks(living, player, |slot, stack| {
            if stack
                .get_data_component::<EnchantmentsImpl>()
                .is_some_and(|enchantments| !enchantments.enchantment.is_empty())
            {
                stacks.push((slot.clone(), stack.clone()));
            }
        });
        // Vanilla visits `EquipmentSlot.VALUES`, which decides whose effects draw first.
        stacks.sort_by_key(|(slot, _)| slot.discriminant());
        stacks
    }

    pub(crate) fn visit_equipped_stacks(
        living: &LivingEntity,
        player: Option<&Player>,
        mut visit: impl FnMut(&EquipmentSlot, &ItemStack),
    ) {
        if let Some(player) = player {
            let main = player
                .inventory
                .main_inventory
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            visit(
                &EquipmentSlot::MAIN_HAND,
                &main[player.inventory.get_selected_slot() as usize],
            );
        }
        let equipment = living
            .entity_equipment
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match player {
            Some(player) => {
                for slot in player.inventory.equipment_slots.values() {
                    visit(
                        slot,
                        equipment.equipment.get(slot).unwrap_or(ItemStack::EMPTY),
                    );
                }
            }
            None => {
                for (slot, stack) in &equipment.equipment {
                    visit(slot, stack);
                }
            }
        }
    }

    fn requirements_match(
        requirements: Option<LootCondition>,
        params: &LootContextParameters<'_>,
        level: i32,
    ) -> bool {
        requirements.is_none_or(|requirements| {
            let params = LootContextParameters {
                enchantment_level: Some(level),
                ..params.clone()
            };
            crate::world::loot::test_loot_condition(requirements, &params)
        })
    }

    fn post_attack_target<'a>(
        affected: Option<EnchantmentTarget>,
        victim: &'a dyn EntityBase,
        attacker: Option<&'a dyn EntityBase>,
        direct_entity: Option<&'a dyn EntityBase>,
    ) -> Option<&'a Entity> {
        match affected? {
            EnchantmentTarget::Attacker => attacker.map(EntityBase::get_entity),
            EnchantmentTarget::DamagingEntity => direct_entity.map(EntityBase::get_entity),
            EnchantmentTarget::Victim => Some(victim.get_entity()),
        }
    }

    fn apply_post_attack_effect(
        world: &Arc<World>,
        level: i32,
        effect: &EnchantmentEntityEffect,
        owner: Option<&Arc<Player>>,
        target: &Entity,
        holder: &dyn EntityBase,
        slot: &EquipmentSlot,
    ) {
        match effect {
            EnchantmentEntityEffect::AllOf { effects } => {
                for effect in *effects {
                    Self::apply_post_attack_effect(
                        world, level, effect, owner, target, holder, slot,
                    );
                }
            }
            EnchantmentEntityEffect::ChangeItemDamage { amount } => {
                if let Some(living) = holder.get_living_entity() {
                    living.damage_equipped_item(world, slot, amount.calculate(level) as i32);
                }
            }
            EnchantmentEntityEffect::DamageEntity {
                min_damage,
                max_damage,
                damage_type,
            } => {
                let damage =
                    DamageEntity::new(min_damage.clone(), max_damage.clone(), *damage_type)
                        .calculate_damage(level, &target.random);
                let damage_type = damage_type.copied().unwrap_or(DamageType::GENERIC);
                let target_entity = world
                    .get_player_by_id(target.entity_id)
                    .map(|p| p as Arc<dyn EntityBase>)
                    .or_else(|| world.get_entity_by_id(target.entity_id));
                if let Some(target_entity) = target_entity {
                    target_entity.damage_with_context(
                        target_entity.as_ref(),
                        damage,
                        damage_type,
                        None,
                        Some(holder),
                        Some(holder),
                    );
                }
            }
            _ => effect.apply(world, level, owner, Some(target), target.pos.load()),
        }
    }

    fn apply_post_attack_effects(
        world: &Arc<World>,
        victim: &dyn EntityBase,
        weapon: Option<&ItemStack>,
        attacker: Option<&dyn EntityBase>,
        direct_entity: Option<&dyn EntityBase>,
        damage_type: DamageType,
    ) {
        let params =
            LootContextParameters::for_damage(world, victim, damage_type, direct_entity, attacker);

        if let Some(living) = victim.get_living_entity() {
            let owner = world.get_player_by_id(victim.get_entity().entity_id);
            Self::run_iteration_on_equipment(
                living,
                owner.as_deref(),
                |enchantment, level, slot| {
                    for targeted_effect in enchantment.get_post_attack_effects() {
                        if targeted_effect.enchanted != Some(EnchantmentTarget::Victim)
                            || !Self::requirements_match(
                                targeted_effect.requirements,
                                &params,
                                level,
                            )
                        {
                            continue;
                        }
                        if let Some(target) = Self::post_attack_target(
                            targeted_effect.affected,
                            victim,
                            attacker,
                            direct_entity,
                        ) {
                            Self::apply_post_attack_effect(
                                world,
                                level,
                                &targeted_effect.effect,
                                owner.as_ref(),
                                target,
                                victim,
                                slot,
                            );
                        }
                    }
                },
            );
        }

        if let Some(weapon) = weapon
            && let Some(attacker) = attacker
        {
            let owner = world.get_player_by_id(attacker.get_entity().entity_id);
            Self::run_iteration_on_item(weapon, |enchantment, level| {
                if !Self::works_in(enchantment, &EquipmentSlot::MAIN_HAND) {
                    return;
                }
                for targeted_effect in enchantment.get_post_attack_effects() {
                    if targeted_effect.enchanted != Some(EnchantmentTarget::Attacker)
                        || !Self::requirements_match(targeted_effect.requirements, &params, level)
                    {
                        continue;
                    }
                    if let Some(target) = Self::post_attack_target(
                        targeted_effect.affected,
                        victim,
                        Some(attacker),
                        direct_entity,
                    ) {
                        Self::apply_post_attack_effect(
                            world,
                            level,
                            &targeted_effect.effect,
                            owner.as_ref(),
                            target,
                            attacker,
                            &EquipmentSlot::MAIN_HAND,
                        );
                    }
                }
            });
        }
    }

    /// Applies post-attack enchantment effects for a thrown trident hitting `victim`.
    pub fn on_trident_post_attack(
        world: &Arc<World>,
        trident: &Entity,
        owner: Option<&dyn EntityBase>,
        victim: &dyn EntityBase,
        weapon: &ItemStack,
    ) {
        let attacker = owner.unwrap_or(trident);
        Self::apply_post_attack_effects(
            world,
            victim,
            Some(weapon),
            Some(attacker),
            Some(trident),
            DamageType::TRIDENT,
        );
    }

    /// Seconds to charge the crossbow.
    #[must_use]
    pub fn crossbow_charge_time(crossbow: &ItemStack, seconds: f32) -> f32 {
        Self::modify_unfiltered(crossbow, seconds, |effects| {
            effects.crossbow_charge_time.as_ref()
        })
        .max(0.0)
    }

    #[must_use]
    pub fn trident_spin_attack_strength(trident: &ItemStack) -> f32 {
        Self::modify_unfiltered(trident, 0.0, |effects| {
            effects.trident_spin_attack_strength.as_ref()
        })
    }

    fn modify_unfiltered(
        stack: &ItemStack,
        value: f32,
        effect: impl Fn(&'static EnchantmentEffects) -> Option<&'static EnchantmentValueEffect>,
    ) -> f32 {
        let mut value = value;
        Self::run_iteration_on_item(stack, |enchantment, level| {
            if let Some(effect) = effect(&enchantment.effects) {
                value =
                    Self::process_value(effect, level, value, &LootContextParameters::default());
            }
        });
        value
    }

    pub fn run_location_changed_effects(caller: &dyn EntityBase) {
        let Some(living) = caller.get_living_entity() else {
            return;
        };
        for (slot, stack) in Self::enchanted_stacks(living, caller.get_player()) {
            Self::run_location_changed_effects_in_slot(caller, living, &slot, &stack);
        }
    }

    pub fn run_location_changed_effects_in_slot(
        caller: &dyn EntityBase,
        living: &LivingEntity,
        slot: &EquipmentSlot,
        stack: &ItemStack,
    ) {
        Self::run_iteration_on_item(stack, |enchantment, level| {
            Self::run_enchantment_location_changed(caller, living, slot, enchantment, level);
        });
    }

    pub fn tick_effects(caller: &dyn EntityBase, living: &LivingEntity) {
        if caller.get_player().is_none() && living.entity_equipment.published().is_empty() {
            return;
        }
        let mut has_tick_effects = false;
        Self::visit_equipped_stacks(living, caller.get_player(), |_, stack| {
            Self::run_iteration_on_item(stack, |enchantment, _| {
                has_tick_effects |= !enchantment.effects.tick.is_empty();
            });
        });
        if !has_tick_effects {
            return;
        }
        let world = caller.get_entity().world.load_full();
        Self::run_iteration_on_equipment(
            living,
            caller.get_player(),
            |enchantment, level, slot| {
                for conditional in enchantment.effects.tick {
                    let params = LootContextParameters::for_entity(&world, caller);
                    if Self::requirements_match(conditional.requirements, &params, level) {
                        Self::apply_location_effect(
                            &conditional.effect,
                            caller,
                            living,
                            slot,
                            level,
                            false,
                        );
                    }
                }
            },
        );
    }

    pub fn stop_stale_location_effects(caller: &dyn EntityBase, living: &LivingEntity) {
        let mut active_slots: Vec<EquipmentSlot> = Vec::new();
        {
            let active = living
                .active_location_effects
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if active.is_empty() {
                return;
            }
            for key in active.keys() {
                if !active_slots.contains(&key.0) {
                    active_slots.push(key.0.clone());
                }
            }
        }
        for slot in active_slots {
            let stack = Self::equipped_stack(living, caller.get_player(), &slot);
            Self::stop_location_effects(living, &slot, |_, enchantment| {
                stack.get_enchantment_level(enchantment) == 0
            });
        }
    }

    fn equipped_stack(
        living: &LivingEntity,
        player: Option<&Player>,
        slot: &EquipmentSlot,
    ) -> ItemStack {
        player.map_or_else(
            || {
                living
                    .entity_equipment
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .get(slot)
            },
            |player| {
                player.inventory.equipment_slot_index(slot).map_or_else(
                    || ItemStack::EMPTY.clone(),
                    |index| player.inventory.get_stack(index),
                )
            },
        )
    }

    pub fn stop_location_based_effects(living: &LivingEntity) {
        let slots: Vec<EquipmentSlot> = living
            .active_location_effects
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .keys()
            .map(|key| key.0.clone())
            .collect();
        for slot in slots {
            Self::stop_location_based_effects_in_slot(living, &slot);
        }
    }

    pub fn stop_location_based_effects_in_slot(living: &LivingEntity, slot: &EquipmentSlot) {
        Self::stop_location_effects(living, slot, |_, _| true);
    }

    fn stop_location_effects(
        living: &LivingEntity,
        slot: &EquipmentSlot,
        filter: impl Fn(&ActiveLocationEffectKey, &'static Enchantment) -> bool,
    ) {
        let mut stopped = Vec::new();
        living
            .active_location_effects
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .retain(|key, enchantment| {
                if key.0 == *slot && filter(key, enchantment) {
                    stopped.push((key.2, *enchantment));
                    false
                } else {
                    true
                }
            });
        for (index, enchantment) in stopped {
            if let Some(conditional) = enchantment.effects.location_changed.get(index) {
                Self::deactivate_location_effect(&conditional.effect, living, slot);
            }
        }
    }

    fn run_enchantment_location_changed(
        caller: &dyn EntityBase,
        living: &LivingEntity,
        slot: &EquipmentSlot,
        enchantment: &'static Enchantment,
        level: i32,
    ) {
        if enchantment.effects.location_changed.is_empty() {
            return;
        }
        if !Self::works_in(enchantment, slot) {
            Self::stop_location_effects(living, slot, |key, _| key.1 == enchantment.id);
            return;
        }

        let world = caller.get_entity().world.load_full();
        for (index, conditional) in enchantment.effects.location_changed.iter().enumerate() {
            let key = (slot.clone(), enchantment.id, index);
            let was_active = living
                .active_location_effects
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .contains_key(&key);
            let params = LootContextParameters {
                enchantment_active: Some(was_active),
                ..LootContextParameters::for_entity(&world, caller)
            };
            if Self::requirements_match(conditional.requirements, &params, level) {
                if !was_active {
                    living
                        .active_location_effects
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .insert(key, enchantment);
                }
                Self::apply_location_effect(
                    &conditional.effect,
                    caller,
                    living,
                    slot,
                    level,
                    !was_active,
                );
            } else {
                let removed = living
                    .active_location_effects
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .remove(&key);
                if removed.is_some() {
                    Self::deactivate_location_effect(&conditional.effect, living, slot);
                }
            }
        }
    }

    fn apply_location_effect(
        effect: &EnchantmentEntityEffect,
        caller: &dyn EntityBase,
        living: &LivingEntity,
        slot: &EquipmentSlot,
        level: i32,
        became_active: bool,
    ) {
        match effect {
            EnchantmentEntityEffect::Attribute {
                id,
                attribute,
                amount,
                operation,
            } => {
                if became_active {
                    let modifier = Self::attribute_modifier(id, amount, operation, level, slot);
                    living.update_attribute(attribute, |instance| {
                        instance.add_or_replace_modifier(modifier);
                    });
                    send_attribute_updates_for_living(living, vec![(*attribute).clone()]);
                }
            }
            EnchantmentEntityEffect::ChangeItemDamage { amount } => {
                let world = caller.get_entity().world.load_full();
                living.damage_equipped_item(&world, slot, amount.calculate(level) as i32);
            }
            EnchantmentEntityEffect::AllOf { effects } => {
                for effect in *effects {
                    Self::apply_location_effect(effect, caller, living, slot, level, became_active);
                }
            }
            other => {
                let entity = caller.get_entity();
                let world = entity.world.load_full();
                other.apply(&world, level, None, Some(entity), entity.pos.load());
            }
        }
    }

    #[must_use]
    pub fn attribute_modifier(
        id: &str,
        amount: &LevelBasedValue,
        operation: &Operation,
        level: i32,
        slot: &EquipmentSlot,
    ) -> Modifier {
        Modifier {
            id: format!("{id}/{}", slot.to_name()),
            amount: f64::from(amount.calculate(level)),
            operation: match operation {
                Operation::AddValue => ModifierOperation::Add,
                Operation::AddMultipliedBase => ModifierOperation::MultiplyBase,
                Operation::AddMultipliedTotal => ModifierOperation::MultiplyTotal,
            },
        }
    }

    fn deactivate_location_effect(
        effect: &EnchantmentEntityEffect,
        living: &LivingEntity,
        slot: &EquipmentSlot,
    ) {
        match effect {
            EnchantmentEntityEffect::Attribute { id, attribute, .. } => {
                let modifier_id = format!("{id}/{}", slot.to_name());
                living.update_attribute(attribute, |instance| {
                    instance.remove_modifier(&modifier_id);
                });
                send_attribute_updates_for_living(living, vec![(*attribute).clone()]);
            }
            EnchantmentEntityEffect::AllOf { effects } => {
                for effect in *effects {
                    Self::deactivate_location_effect(effect, living, slot);
                }
            }
            _ => {}
        }
    }

    pub fn on_post_piercing_attack(caller: &dyn EntityBase, living: &LivingEntity) {
        let slot = EquipmentSlot::MAIN_HAND;
        let stack = Self::equipped_stack(living, caller.get_player(), &slot);
        let world = caller.get_entity().world.load_full();
        let params = LootContextParameters::for_entity(&world, caller);
        Self::run_iteration_on_item(&stack, |enchantment, level| {
            if !Self::works_in(enchantment, &slot) {
                return;
            }
            for conditional in enchantment.effects.post_piercing_attack {
                if Self::requirements_match(conditional.requirements, &params, level) {
                    Self::apply_location_effect(
                        &conditional.effect,
                        caller,
                        living,
                        &slot,
                        level,
                        false,
                    );
                }
            }
        });
    }

    /// Applies `hit_block` enchantment effects for a projectile hitting `block_pos`.
    pub fn on_hit_block(
        world: &Arc<World>,
        projectile_entity: &Entity,
        owner: Option<&Arc<Player>>,
        block_pos: &BlockPos,
        hit_pos: Vector3<f64>,
        weapon: &ItemStack,
    ) {
        const CLAMP_EPSILON: f64 = 1.0e-5f32 as f64;
        let bx = f64::from(block_pos.0.x);
        let by = f64::from(block_pos.0.y);
        let bz = f64::from(block_pos.0.z);
        let compensated_pos = Vector3::new(
            hit_pos
                .x
                .clamp(bx + CLAMP_EPSILON, bx + 1.0 - CLAMP_EPSILON),
            hit_pos
                .y
                .clamp(by + CLAMP_EPSILON, by + 1.0 - CLAMP_EPSILON),
            hit_pos
                .z
                .clamp(bz + CLAMP_EPSILON, bz + 1.0 - CLAMP_EPSILON),
        );
        let params = LootContextParameters {
            position: Some(compensated_pos),
            block_state: Some(world.get_block_state(block_pos)),
            ..LootContextParameters::for_entity(world, projectile_entity)
        };

        Self::run_iteration_on_item(weapon, |enchantment, level| {
            for conditional_effect in enchantment.effects.hit_block {
                if Self::requirements_match(conditional_effect.requirements, &params, level) {
                    conditional_effect.effect.apply(
                        world,
                        level,
                        owner,
                        Some(projectile_entity),
                        compensated_pos,
                    );
                }
            }
        });
    }
}
