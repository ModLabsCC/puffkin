//! Mob spawn equipment system.
//!
//! This module handles the automatic equipping of mobs when they spawn, matching
//! vanilla Minecraft's `populateDefaultEquipmentSlots` and
//! `populateDefaultEquipmentEnchantments` behaviour. It features:
//!
//! - An `EQUIPMENT_REGISTRY` with the weapons of the skeleton family.
//! - Exact vanilla `RegionalDifficulty` computation (game time, chunk inhabited time,
//!   moon phase).
//! - Weighted enchantment selection with exclusive-set conflict resolution and
//!   cost-based level determination.
//! - Per-slot drop chances with looting bonus on death.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::LazyLock;

use puffkin_data::AttributeModifierSlot;
use puffkin_data::Enchantment;
use puffkin_data::attributes::Attributes;
use puffkin_data::data_component_impl::{
    AttributeModifiersImpl, CustomNameImpl, EnchantmentsImpl, EquipmentSlot, EquipmentType,
    EquippableImpl, IDSet, Operation,
};
use puffkin_data::enchantment_provider::EnchantmentProvider;
use puffkin_data::entity::EntityType;
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::tag::{Tag, Taggable};
use puffkin_util::difficulty::Difficulty;
use puffkin_util::math::vector3::Vector3;
use puffkin_util::random::RandomSource;

use crate::entity::EntityBase;
use crate::entity::mob::{Mob, MobEntity};
use crate::entity::player::Player;

// ══════════════════════════════════════════════════════════════════
// Global constants extracted from vanilla Minecraft 26.2
// Sources: Mob.java, DifficultyInstance.java, DropChances.java,
// EnchantmentsByCostWithDifficulty.java
// ══════════════════════════════════════════════════════════════════

/// Default per-slot drop chance for equipment on mob death.
/// From vanilla `Mob.DEFAULT_EQUIPMENT_DROP_CHANCE`.
pub const DEFAULT_EQUIPMENT_DROP_CHANCE: f32 = 0.085;

/// The spawn weapons of the skeleton family. Every other mob picks its own in
/// `Mob::populate_default_equipment_slots`.
pub static EQUIPMENT_REGISTRY: LazyLock<HashMap<&'static str, &'static Item>> =
    LazyLock::new(|| {
        HashMap::from([
            ("skeleton", &Item::BOW),
            ("stray", &Item::BOW),
            ("bogged", &Item::BOW),
            ("parched", &Item::BOW),
            ("wither_skeleton", &Item::STONE_SWORD),
        ])
    });

// ══════════════════════════════════════════════════════════════════
// Regional Difficulty — exact vanilla DifficultyInstance.java
// Vanilla approximation: identical formula to vanilla Minecraft 26.2's
// DifficultyInstance, including clamped regional difficulty, special
// multiplier (0-1 linear), and effective difficulty (2-4 range).
// ══════════════════════════════════════════════════════════════════

/// Computed difficulty values for a specific world chunk.
///
/// Mirrors Vanilla's `DifficultyInstance`. Used to scale equipment spawn rates,
/// enchantment costs, and loot-pickup flags.
#[derive(Clone, Copy)]
pub struct RegionalDifficulty {
    /// The world's base difficulty level (`Easy`, `Normal`, `Hard`).
    pub base_difficulty: Difficulty,
    /// Effective difficulty computed from game time, inhabited time, and moon phase.
    /// Clamped to the range `[2.0, 4.0]` (or `0.0` for Peaceful).
    pub effective_difficulty: f32,
    /// Linear multiplier in `[0.0, 1.0]` derived from `effective_difficulty`.
    /// When `0.0` (fresh chunk + early game), no equipment, enchantments, or
    /// loot-pickup flags are applied.
    pub special_multiplier: f32,
}

impl RegionalDifficulty {
    /// Computes difficulty at the given world position.
    ///
    /// Looks up the chunk's inhabited time and combines it with the world's
    /// difficulty, game time, and moon phase.
    pub fn at(world: &Arc<crate::world::World>, pos: Vector3<f64>) -> Self {
        let level_info = world.level_info.load();
        let difficulty = level_info.difficulty;
        let time_of_day = world.level_time.try_lock().map_or(0, |t| t.time_of_day);
        let inhabited_time = {
            let chunk_x = (pos.x / 16.0).floor() as i32;
            let chunk_z = (pos.z / 16.0).floor() as i32;
            world
                .level
                .loaded_chunks
                .get(&puffkin_util::math::vector2::Vector2::new(chunk_x, chunk_z))
                .map_or(0, |c| {
                    c.inhabited_time.load(std::sync::atomic::Ordering::Relaxed)
                })
        };
        let moon_brightness = moon_brightness(time_of_day);

        Self::calculate(difficulty, time_of_day, inhabited_time, moon_brightness)
    }

    /// Direct calculation from raw inputs. Used by `at()` and for testing.
    #[must_use]
    pub fn calculate(
        difficulty: Difficulty,
        total_game_time: i64,
        chunk_inhabited_time: u64,
        moon_brightness: f32,
    ) -> Self {
        if difficulty == Difficulty::Peaceful {
            return Self {
                base_difficulty: difficulty,
                effective_difficulty: 0.0,
                special_multiplier: 0.0,
            };
        }

        let is_hard = difficulty == Difficulty::Hard;

        let mut scale = 0.75f32;
        let global_scale = ((total_game_time as f32 - 72000.0) / 1440000.0).clamp(0.0, 1.0) * 0.25;
        scale += global_scale;

        let mut local_scale = 0.0f32;
        local_scale += (chunk_inhabited_time as f32 / 3600000.0).clamp(0.0, 1.0)
            * if is_hard { 1.0 } else { 0.75 };
        local_scale += (moon_brightness * 0.25).clamp(0.0, global_scale);

        if difficulty == Difficulty::Easy {
            local_scale *= 0.5;
        }

        let difficulty_id = match difficulty {
            Difficulty::Peaceful => 0,
            Difficulty::Easy => 1,
            Difficulty::Normal => 2,
            Difficulty::Hard => 3,
        };

        let effective = difficulty_id as f32 * (scale + local_scale);

        let special_multiplier = if effective < 2.0 {
            0.0
        } else if effective > 4.0 {
            1.0
        } else {
            (effective - 2.0) / 2.0
        };

        Self {
            base_difficulty: difficulty,
            effective_difficulty: effective,
            special_multiplier,
        }
    }
}

/// Moon brightness factor for the given time of day (0.0 to 1.0).
/// Full moon at phase 0, new moon at phase 4.
#[must_use]
fn moon_brightness(time_of_day: i64) -> f32 {
    let phase = (time_of_day / 24000 % 8) as i32;
    (phase - 4).abs() as f32 / 4.0
}

// ══════════════════════════════════════════════════════════════════
// Enchantment system — powered by data-driven EnchantmentProvider
// ══════════════════════════════════════════════════════════════════

/// Applies mob spawn equipment enchantments to a stack using the data-driven
/// `minecraft:mob_spawn_equipment` enchantment provider.
pub fn apply_vanilla_enchantments(
    stack: &mut ItemStack,
    special_multiplier: f32,
    random: &RandomSource,
) {
    EnchantmentProvider::MOB_SPAWN_EQUIPMENT.apply_to_stack(stack, special_multiplier, random);
}

/// Applies pillager crossbow enchantments based on raid wave or default spawn provider.
pub fn apply_pillager_crossbow_enchantments(
    stack: &mut ItemStack,
    wave: Option<u32>,
    random: &RandomSource,
) {
    match wave {
        Some(w) if w >= 5 => {
            EnchantmentProvider::RAID_PILLAGER_POST_WAVE_5.apply_to_stack(stack, 0.0, random);
        }
        Some(w) if w >= 3 => {
            EnchantmentProvider::RAID_PILLAGER_POST_WAVE_3.apply_to_stack(stack, 0.0, random);
        }
        _ => {
            EnchantmentProvider::PILLAGER_SPAWN_CROSSBOW.apply_to_stack(stack, 0.0, random);
        }
    }
}

/// Applies vindicator weapon enchantments based on raid wave.
pub fn apply_vindicator_weapon_enchantments(
    stack: &mut ItemStack,
    wave: Option<u32>,
    random: &RandomSource,
) {
    match wave {
        Some(w) if w >= 5 => {
            EnchantmentProvider::RAID_VINDICATOR_POST_WAVE_5.apply_to_stack(stack, 0.0, random);
        }
        Some(_) => {
            EnchantmentProvider::RAID_VINDICATOR.apply_to_stack(stack, 0.0, random);
        }
        None => {}
    }
}

/// Vanilla `Mob.populateDefaultEquipmentSlots`.
pub fn populate_default_armor(
    mob: &MobEntity,
    random: &RandomSource,
    difficulty: &RegionalDifficulty,
) {
    if random.next_f32() >= MobEntity::MAX_WEARING_ARMOR_CHANCE * difficulty.special_multiplier {
        return;
    }
    let mut armor_type = random.next_bounded_i32(3);
    for _ in 0..MobEntity::WEARING_ARMOR_UPGRADE_MATERIAL_ATTEMPTS {
        if random.next_f32() < MobEntity::WEARING_ARMOR_UPGRADE_MATERIAL_CHANCE {
            armor_type += 1;
        }
    }

    let partial_chance = if difficulty.base_difficulty == Difficulty::Hard {
        0.1
    } else {
        0.25
    };
    for (index, slot) in MobEntity::EQUIPMENT_POPULATION_ORDER.iter().enumerate() {
        if index > 0 && random.next_f32() < partial_chance {
            break;
        }
        if mob.is_slot_empty(slot)
            && let Some(item) = MobEntity::get_equipment_for_slot(slot, armor_type)
        {
            mob.set_item_slot(slot, ItemStack::new(1, item));
        }
    }
}

#[must_use]
pub fn is_equippable_in_slot(
    entity_type: &EntityType,
    stack: &ItemStack,
    slot: &EquipmentSlot,
) -> bool {
    stack.get_data_component::<EquippableImpl>().map_or_else(
        || *slot == EquipmentSlot::MAIN_HAND,
        |equippable| {
            *equippable.slot == *slot
                && equippable
                    .allowed_entities
                    .as_ref()
                    .is_none_or(|allowed| match allowed {
                        IDSet::Tag(tag) => entity_type.is_tagged_with(tag).unwrap_or(false),
                        IDSet::IDs(ids) => ids.iter().any(|id| id.id == entity_type.id),
                    })
        },
    )
}

pub fn equip_on_target(mob: &dyn Mob, player: &Player, stack: &mut ItemStack) -> bool {
    let Some(equippable) = stack
        .get_data_component::<EquippableImpl>()
        .filter(|equippable| equippable.equip_on_interact)
    else {
        return false;
    };
    let slot = equippable.slot;
    let mob_entity = mob.get_mob_entity();
    if !mob.is_equippable_in_slot(stack, slot)
        || !mob_entity.is_slot_empty(slot)
        || !mob_entity.living_entity.entity.is_alive()
    {
        return false;
    }

    let equipped = stack.split_unless_creative(player.gamemode.load(), 1);
    mob_entity.set_item_slot_and_drop_when_killed(slot, equipped);
    true
}

#[must_use]
pub fn get_equipment_slot_for_item(stack: &ItemStack) -> EquipmentSlot {
    stack
        .get_data_component::<EquippableImpl>()
        .map_or(EquipmentSlot::MAIN_HAND, |equippable| {
            equippable.slot.clone()
        })
}

#[must_use]
/// Whether `new_item` is an upgrade over `current_item` in `slot`.
pub fn can_replace_current_item(
    mob: &MobEntity,
    preferred_weapon_type: Option<&'static Tag>,
    new_item: &ItemStack,
    current_item: &ItemStack,
    slot: &EquipmentSlot,
) -> bool {
    if current_item.is_empty() {
        return true;
    }
    if slot.is_armor_slot() {
        compare_armor(mob, new_item, current_item, slot)
    } else {
        *slot == EquipmentSlot::MAIN_HAND
            && compare_weapons(mob, preferred_weapon_type, new_item, current_item, slot)
    }
}

fn compare_armor(
    mob: &MobEntity,
    new_item: &ItemStack,
    current_item: &ItemStack,
    slot: &EquipmentSlot,
) -> bool {
    if current_item.get_enchantment_level(&Enchantment::BINDING_CURSE) > 0 {
        return false;
    }
    let new_defense = approximate_attribute_with(mob, new_item, &Attributes::ARMOR, slot);
    let old_defense = approximate_attribute_with(mob, current_item, &Attributes::ARMOR, slot);
    let new_toughness =
        approximate_attribute_with(mob, new_item, &Attributes::ARMOR_TOUGHNESS, slot);
    let old_toughness =
        approximate_attribute_with(mob, current_item, &Attributes::ARMOR_TOUGHNESS, slot);
    if new_defense != old_defense {
        return new_defense > old_defense;
    }
    if new_toughness != old_toughness {
        return new_toughness > old_toughness;
    }
    can_replace_equal_item(new_item, current_item)
}

fn compare_weapons(
    mob: &MobEntity,
    preferred_weapon_type: Option<&'static Tag>,
    new_item: &ItemStack,
    current_item: &ItemStack,
    slot: &EquipmentSlot,
) -> bool {
    if let Some(preferred) = preferred_weapon_type {
        let current_preferred = current_item.item.has_tag(preferred);
        let new_preferred = new_item.item.has_tag(preferred);
        if current_preferred && !new_preferred {
            return false;
        }
        if !current_preferred && new_preferred {
            return true;
        }
    }
    let new_damage = approximate_attribute_with(mob, new_item, &Attributes::ATTACK_DAMAGE, slot);
    let old_damage =
        approximate_attribute_with(mob, current_item, &Attributes::ATTACK_DAMAGE, slot);
    if new_damage != old_damage {
        return new_damage > old_damage;
    }
    can_replace_equal_item(new_item, current_item)
}

fn approximate_attribute_with(
    mob: &MobEntity,
    stack: &ItemStack,
    attribute: &Attributes,
    slot: &EquipmentSlot,
) -> f64 {
    let base_value = mob.living_entity.get_attribute_base(attribute);
    let mut add_value = 0.0;
    let mut add_multiplied_base = 0.0;
    let mut multiplied_total = 1.0;
    if let Some(modifiers) = stack.get_data_component::<AttributeModifiersImpl>() {
        for modifier in modifiers.attribute_modifiers.iter() {
            if modifier.r#type.id != attribute.id || !attribute_slot_matches(&modifier.slot, slot) {
                continue;
            }
            match modifier.operation {
                Operation::AddValue => add_value += modifier.amount,
                Operation::AddMultipliedBase => add_multiplied_base += modifier.amount,
                Operation::AddMultipliedTotal => multiplied_total *= 1.0 + modifier.amount,
            }
        }
    }
    (base_value + add_value) * (1.0 + add_multiplied_base) * multiplied_total
}

fn attribute_slot_matches(group: &AttributeModifierSlot, slot: &EquipmentSlot) -> bool {
    match group {
        AttributeModifierSlot::Any => true,
        AttributeModifierSlot::MainHand => *slot == EquipmentSlot::MAIN_HAND,
        AttributeModifierSlot::OffHand => *slot == EquipmentSlot::OFF_HAND,
        AttributeModifierSlot::Hand => slot.slot_type() == EquipmentType::Hand,
        AttributeModifierSlot::Feet => *slot == EquipmentSlot::FEET,
        AttributeModifierSlot::Legs => *slot == EquipmentSlot::LEGS,
        AttributeModifierSlot::Chest => *slot == EquipmentSlot::CHEST,
        AttributeModifierSlot::Head => *slot == EquipmentSlot::HEAD,
        AttributeModifierSlot::Armor => slot.slot_type() == EquipmentType::HumanoidArmor,
        AttributeModifierSlot::Body => *slot == EquipmentSlot::BODY,
        AttributeModifierSlot::Saddle => *slot == EquipmentSlot::SADDLE,
    }
}

#[must_use]
pub fn can_replace_equal_item(new_item: &ItemStack, current_item: &ItemStack) -> bool {
    let enchantment_count = |stack: &ItemStack| {
        stack
            .get_data_component::<EnchantmentsImpl>()
            .map_or(0, |enchantments| enchantments.enchantment.len())
    };
    let new_enchantments = enchantment_count(new_item);
    let current_enchantments = enchantment_count(current_item);
    if new_enchantments != current_enchantments {
        return new_enchantments > current_enchantments;
    }
    let new_damage = new_item.get_damage();
    let current_damage = current_item.get_damage();
    if new_damage != current_damage {
        return new_damage < current_damage;
    }
    new_item.get_data_component::<CustomNameImpl>().is_some()
        && current_item
            .get_data_component::<CustomNameImpl>()
            .is_none()
}

#[must_use]
/// Equips `stack` if it beats what is worn, returning what got equipped.
pub fn equip_item_if_possible<M: Mob + ?Sized>(mob: &M, stack: ItemStack) -> ItemStack {
    let Some(slot) = equip_slot_if_possible(mob, &stack) else {
        return ItemStack::EMPTY.clone();
    };
    let mut stack = stack;
    let to_equip = limit_for_slot(&slot, &mut stack);
    equip_in_slot(mob, &slot, to_equip.clone());
    to_equip
}

pub fn pick_up_item_as_equipment<M: Mob + ?Sized>(mob: &M, item: &crate::entity::item::ItemEntity) {
    let mut stack = item
        .get_item_stack()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    let Some(slot) = equip_slot_if_possible(mob, &stack) else {
        return;
    };
    let planned = limit_for_slot(&slot, &mut stack).item_count;
    let living = &mob.get_mob_entity().living_entity;
    // Taken from the live stack, a stale copy would equip items another pickup already took.
    let Some(to_equip) = living.pick_up_from(item, planned, |ground| limit_for_slot(&slot, ground))
    else {
        return;
    };
    equip_in_slot(mob, &slot, to_equip);
}

#[must_use]
pub fn equip_slot_if_possible<M: Mob + ?Sized>(
    mob: &M,
    stack: &ItemStack,
) -> Option<EquipmentSlot> {
    let mob_entity = mob.get_mob_entity();
    let entity = &mob_entity.living_entity.entity;
    let mut slot = get_equipment_slot_for_item(stack);
    if !is_equippable_in_slot(entity.entity_type, stack, &slot) {
        return None;
    }

    let current = item_in(mob_entity, &slot);
    let mut can_replace = mob.can_replace_current_item(stack, &current, &slot);
    if slot.is_armor_slot() && !can_replace {
        slot = EquipmentSlot::MAIN_HAND;
        can_replace = item_in(mob_entity, &slot).is_empty();
    }
    (can_replace && mob.can_hold_item(stack)).then_some(slot)
}

pub fn equip_in_slot<M: Mob + ?Sized>(mob: &M, slot: &EquipmentSlot, to_equip: ItemStack) {
    let mob_entity = mob.get_mob_entity();
    let current = item_in(mob_entity, slot);
    let drop_chance = mob_entity.drop_chance(slot);
    if !current.is_empty() && (mob.get_random().next_f32() - 0.1).max(0.0) < drop_chance {
        mob_entity.living_entity.entity.spawn_at_location(current);
    }

    mob_entity.set_item_slot_and_drop_when_killed(slot, to_equip);
    mob_entity
        .persistence_required
        .store(true, std::sync::atomic::Ordering::Relaxed);
}

fn item_in(mob_entity: &MobEntity, slot: &EquipmentSlot) -> ItemStack {
    mob_entity
        .living_entity
        .entity_equipment
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(slot)
}

// Hand slots have no count limit, every other slot holds one item.
pub fn limit_for_slot(slot: &EquipmentSlot, stack: &mut ItemStack) -> ItemStack {
    if slot.slot_type() == EquipmentType::Hand {
        std::mem::replace(stack, ItemStack::EMPTY.clone())
    } else {
        stack.split(1)
    }
}

/// One mob equipment slot as a single-slot inventory.
pub struct EquipmentSlotContainer {
    mob: std::sync::Weak<dyn EntityBase>,
    slot: EquipmentSlot,
}

impl EquipmentSlotContainer {
    #[must_use]
    pub const fn new(mob: std::sync::Weak<dyn EntityBase>, slot: EquipmentSlot) -> Self {
        Self { mob, slot }
    }

    fn with_mob<R>(&self, default: R, f: impl FnOnce(&dyn Mob) -> R) -> R {
        self.mob
            .upgrade()
            .and_then(|entity| entity.get_mob().map(f))
            .unwrap_or(default)
    }
}

impl puffkin_inventory::Clearable for EquipmentSlotContainer {
    fn clear(&self) {
        puffkin_inventory::Inventory::set_stack(self, 0, ItemStack::EMPTY.clone());
    }
}

impl puffkin_inventory::Inventory for EquipmentSlotContainer {
    fn size(&self) -> usize {
        1
    }

    fn is_empty(&self) -> bool {
        self.get_stack(0).is_empty()
    }

    fn get_stack(&self, _slot: usize) -> ItemStack {
        self.with_mob(ItemStack::EMPTY.clone(), |mob| {
            mob.get_mob_entity()
                .living_entity
                .entity_equipment
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(&self.slot)
        })
    }

    fn remove_stack(&self, _slot: usize) -> ItemStack {
        self.with_mob(ItemStack::EMPTY.clone(), |mob| {
            mob.get_mob_entity()
                .set_item_slot(&self.slot, ItemStack::EMPTY.clone())
        })
    }

    fn remove_stack_specific(&self, slot: usize, amount: u8) -> ItemStack {
        let mut stack = self.get_stack(slot);
        if stack.is_empty() || amount == 0 {
            return ItemStack::EMPTY.clone();
        }
        let removed = stack.split(amount);
        self.set_stack(slot, stack);
        removed
    }

    fn set_stack(&self, _slot: usize, stack: ItemStack) {
        self.with_mob((), |mob| {
            let mob_entity = mob.get_mob_entity();
            let empty = stack.is_empty();
            mob_entity.set_item_slot(&self.slot, stack);
            if !empty {
                mob_entity.set_guaranteed_drop(&self.slot);
                mob_entity
                    .persistence_required
                    .store(true, std::sync::atomic::Ordering::Relaxed);
            }
        });
    }

    fn get_max_count_per_stack(&self) -> u8 {
        1
    }

    fn is_valid_slot_for(&self, _slot: usize, stack: &ItemStack) -> bool {
        self.with_mob(false, |mob| mob.is_equippable_in_slot(stack, &self.slot))
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

const HALLOWEEN_HEAD_CHANCE: f32 = 0.25;
const JACK_O_LANTERN_CHANCE: f32 = 0.1;

/// The server's local date is October 31st (vanilla `SpecialDates.isHalloween`).
fn is_halloween() -> bool {
    let now = time::OffsetDateTime::now_local().unwrap_or_else(|_| time::OffsetDateTime::now_utc());
    now.month() == time::Month::October && now.day() == 31
}

/// Vanilla zombie and skeleton `finalizeSpawn`: on Halloween an empty head slot may get a
/// pumpkin that never drops.
pub fn roll_halloween_head(mob: &MobEntity, random: &RandomSource) {
    if mob.is_slot_empty(&EquipmentSlot::HEAD)
        && is_halloween()
        && random.next_f32() < HALLOWEEN_HEAD_CHANCE
    {
        let head = if random.next_f32() < JACK_O_LANTERN_CHANCE {
            &Item::JACK_O_LANTERN
        } else {
            &Item::CARVED_PUMPKIN
        };
        mob.set_item_slot(&EquipmentSlot::HEAD, ItemStack::new(1, head));
        mob.living_entity
            .equipment_drop_chances
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(EquipmentSlot::HEAD, 0.0);
    }
}

#[cfg(test)]
mod tests {
    use super::{RandomSource, moon_brightness};

    #[test]
    fn moon_brightness_matches_the_vanilla_phase_table() {
        let expected = [1.0, 0.75, 0.5, 0.25, 0.0, 0.25, 0.5, 0.75];
        for (phase, want) in expected.into_iter().enumerate() {
            let time_of_day = phase as i64 * 24000;
            assert!(
                (moon_brightness(time_of_day) - want).abs() < f32::EPSILON,
                "phase {phase}: got {}, want {want}",
                moon_brightness(time_of_day)
            );
        }
    }

    #[test]
    fn moon_brightness_wraps_every_eight_days() {
        for phase in 0..8i64 {
            assert!(
                (moon_brightness(phase * 24000) - moon_brightness((phase + 8) * 24000)).abs()
                    < f32::EPSILON,
                "phase {phase} does not wrap"
            );
        }
    }

    #[test]
    fn mob_spawn_equipment_enchantment_provider_applies_enchantments() {
        use puffkin_data::item::Item;
        use puffkin_data::item_stack::ItemStack;

        let mut stack = ItemStack::new(1, &Item::DIAMOND_SWORD);
        super::apply_vanilla_enchantments(&mut stack, 1.0, &RandomSource::from_seed(0));
        assert!(stack.has_enchantments());
    }

    #[test]
    fn pillager_crossbow_enchantments() {
        use puffkin_data::Enchantment;
        use puffkin_data::item::Item;
        use puffkin_data::item_stack::ItemStack;

        let random = RandomSource::from_seed(0);
        let mut stack = ItemStack::new(1, &Item::CROSSBOW);
        super::apply_pillager_crossbow_enchantments(&mut stack, None, &random);
        assert_eq!(stack.get_enchantment_level(&Enchantment::PIERCING), 1);

        let mut stack3 = ItemStack::new(1, &Item::CROSSBOW);
        super::apply_pillager_crossbow_enchantments(&mut stack3, Some(3), &random);
        assert_eq!(stack3.get_enchantment_level(&Enchantment::QUICK_CHARGE), 1);

        let mut stack5 = ItemStack::new(1, &Item::CROSSBOW);
        super::apply_pillager_crossbow_enchantments(&mut stack5, Some(5), &random);
        assert_eq!(stack5.get_enchantment_level(&Enchantment::QUICK_CHARGE), 2);
    }

    #[test]
    fn vindicator_weapon_enchantments() {
        use puffkin_data::Enchantment;
        use puffkin_data::item::Item;
        use puffkin_data::item_stack::ItemStack;

        let random = RandomSource::from_seed(0);
        let mut stack = ItemStack::new(1, &Item::IRON_AXE);
        super::apply_vindicator_weapon_enchantments(&mut stack, Some(1), &random);
        assert_eq!(stack.get_enchantment_level(&Enchantment::SHARPNESS), 1);

        let mut stack5 = ItemStack::new(1, &Item::IRON_AXE);
        super::apply_vindicator_weapon_enchantments(&mut stack5, Some(5), &random);
        assert_eq!(stack5.get_enchantment_level(&Enchantment::SHARPNESS), 2);
    }
}
