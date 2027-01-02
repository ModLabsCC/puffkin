use crate::{entity::EntityBase, server::recipe::Cooking, world::World};
use puffkin_data::BlockState;
use puffkin_data::damage::DamageType;
use puffkin_data::data_component_impl::EnchantmentsImpl;
use puffkin_data::entity::EntityType;
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::recipes::CookingRecipeKind;
use puffkin_data::tag::Taggable;
use puffkin_util::identifier::Identifier;
pub use puffkin_util::loot_table::{
    DynamicLootCondition, DynamicLootEntry, DynamicLootEntryKind, DynamicLootFunction,
    DynamicLootPool, DynamicLootTable, LootBonusFormula, LootCondition, LootEntityTarget,
    LootEntry, LootEntryKind, LootFunction, LootFunctionKind, LootNumberProvider, LootPool,
    LootTable,
};
use puffkin_util::random::{RandomImpl, RandomSource, legacy_rand::LegacyRand};
use std::sync::Arc;

use super::random_sequences::SequenceRandom;

mod generation;
mod predicates;

#[derive(Default, Clone)]
pub struct LootContextParameters<'a> {
    pub world: Option<&'a World>,
    pub explosion_radius: Option<f32>,
    pub block_state: Option<&'static BlockState>,
    pub killed_by_player: Option<bool>,
    pub luck: f32,
    pub this_entity: Option<&'a dyn EntityBase>,
    pub killer_entity: Option<&'a dyn EntityBase>,
    pub direct_killer_entity: Option<&'a dyn EntityBase>,
    pub position: Option<puffkin_util::math::vector3::Vector3<f64>>,
    pub world_time: u64,
    pub damage_type: Option<DamageType>,
    pub tool: Option<ItemStack>,
    pub is_raining: Option<bool>,
    pub is_thundering: Option<bool>,
    /// Whether the killed entity was on fire at death time.
    /// Computed from `Entity.fire_ticks > 0`.
    pub is_on_fire: Option<bool>,
    pub direct_attacker_weapon: Option<ItemStack>,
    pub enchantment_level: Option<i32>,
    pub enchantment_active: Option<bool>,
}

impl<'a> LootContextParameters<'a> {
    /// Vanilla `Enchantment.entityContext`.
    #[must_use]
    pub fn for_entity(world: &'a World, entity: &'a dyn EntityBase) -> Self {
        Self {
            world: Some(world),
            this_entity: Some(entity),
            position: Some(entity.get_entity().pos.load()),
            ..Default::default()
        }
    }

    /// Vanilla `Enchantment.damageContext`. `cause` is the attacker, `source` what it hit with.
    #[must_use]
    pub fn for_damage(
        world: &'a World,
        victim: &'a dyn EntityBase,
        damage_type: DamageType,
        source: Option<&'a dyn EntityBase>,
        cause: Option<&'a dyn EntityBase>,
    ) -> Self {
        Self {
            damage_type: Some(damage_type),
            direct_killer_entity: source,
            killer_entity: cause,
            ..Self::for_entity(world, victim)
        }
    }

    /// Vanilla `Enchantment.itemContext`.
    #[must_use]
    pub fn for_item(world: &'a World, item: &ItemStack) -> Self {
        Self {
            world: Some(world),
            tool: Some(item.clone()),
            ..Default::default()
        }
    }
}

fn enchantment_level_chance(
    base: f32,
    per_level_above_first: f32,
    params: &LootContextParameters<'_>,
) -> f32 {
    let level = params.enchantment_level.unwrap_or(0);
    base + per_level_above_first * (level - 1) as f32
}

fn attacker_enchantment_level(params: &LootContextParameters<'_>, name: &str) -> i32 {
    let enchantment = puffkin_data::Enchantment::from_name(name);
    let Some(enchantment) = enchantment else {
        return 0;
    };
    let entity_level = params
        .killer_entity
        .or(params.direct_killer_entity)
        .map_or(0, |entity| {
            crate::enchantment::helper::EnchantmentHelper::get_enchantment_level(
                enchantment,
                entity,
            )
        });
    let weapon_level = params
        .direct_attacker_weapon
        .as_ref()
        .filter(|weapon| !weapon.is_empty())
        .map_or(0, |weapon| weapon.get_enchantment_level(enchantment));
    entity_level.max(weapon_level)
}

fn tool_enchantment_level(params: &LootContextParameters<'_>, name: &str) -> i32 {
    puffkin_data::Enchantment::from_name(name)
        .and_then(|enchantment| {
            params
                .tool
                .as_ref()
                .filter(|tool| !tool.is_empty())
                .map(|tool| tool.get_enchantment_level(enchantment))
        })
        .unwrap_or(0)
}

fn direct_attacker_weapon_has_enchantment(params: &LootContextParameters, tag: &str) -> bool {
    params
        .direct_attacker_weapon
        .as_ref()
        .and_then(|weapon| weapon.get_data_component::<EnchantmentsImpl>())
        .is_some_and(|enchantments| {
            enchantments
                .enchantment
                .iter()
                .any(|(enchantment, _)| enchantment.is_tagged_with(tag) == Some(true))
        })
}

fn smelt(stack: &ItemStack, world: Option<&World>) -> Option<ItemStack> {
    let result = Cooking::find(world, stack, CookingRecipeKind::Smelting)
        .map(|recipe| recipe.result())
        .filter(|result| !result.is_empty());
    if result.is_none() {
        tracing::warn!(
            "Couldn't smelt {} because there is no smelting recipe",
            stack.item.registry_key
        );
    }
    result
}

fn weather_matches(
    params: &LootContextParameters<'_>,
    raining: Option<bool>,
    thundering: Option<bool>,
) -> bool {
    raining.is_none_or(|value| {
        params
            .is_raining
            .or_else(|| params.world.map(World::is_raining))
            .unwrap_or(false)
            == value
    }) && thundering.is_none_or(|value| {
        params
            .is_thundering
            .or_else(|| params.world.map(World::is_thundering))
            .unwrap_or(false)
            == value
    })
}

fn check_dynamic_condition(
    cond: &DynamicLootCondition,
    has_silk_touch: bool,
    has_shears: bool,
    params: &LootContextParameters,
    rng: &mut dyn RandomImpl,
) -> bool {
    match cond {
        DynamicLootCondition::None => true,
        DynamicLootCondition::Never => false,
        DynamicLootCondition::LocationCheck { offset, predicate } => {
            predicates::matches_location(*offset, predicate, params)
        }
        DynamicLootCondition::MatchBlock(predicate) => predicates::matches_block(predicate, params),
        DynamicLootCondition::MatchTool(predicate) => predicates::matches_tool(predicate, params),
        DynamicLootCondition::WeatherCheck {
            raining,
            thundering,
        } => weather_matches(params, *raining, *thundering),
        DynamicLootCondition::EnchantmentActiveCheck { active } => {
            params.enchantment_active == Some(*active)
        }
        DynamicLootCondition::EntityProperties { target, predicate } => {
            predicates::matches_entity(*target, predicate, params)
        }
        DynamicLootCondition::DamageSourceTag { tag, expected } => params
            .damage_type
            .is_some_and(|damage| damage.is_tagged_with(tag) == Some(*expected)),
        DynamicLootCondition::SilkTouch => has_silk_touch,
        DynamicLootCondition::NoSilkTouch => !has_silk_touch,
        DynamicLootCondition::Shears => has_shears,
        DynamicLootCondition::SilkTouchOrShears => has_silk_touch || has_shears,
        DynamicLootCondition::NoSilkTouchOrShears => !has_silk_touch && !has_shears,
        DynamicLootCondition::KilledByPlayer => params.killed_by_player.unwrap_or(false),
        DynamicLootCondition::SurvivesExplosion => params
            .explosion_radius
            .is_none_or(|radius| rng.next_f32() <= 1.0 / radius),
        DynamicLootCondition::RandomChance { chance } => rng.next_f32() < *chance,
        DynamicLootCondition::RandomChanceWithEnchantmentLevel {
            base,
            per_level_above_first,
        } => rng.next_f32() < enchantment_level_chance(*base, *per_level_above_first, params),
        DynamicLootCondition::RandomChanceWithEnchantedBonus {
            enchantment,
            unenchanted_chance,
            enchanted_chance_base,
            enchanted_chance_per_level_above_first,
        } => {
            let level = attacker_enchantment_level(params, enchantment);
            let chance = if level > 0 {
                enchanted_chance_base + enchanted_chance_per_level_above_first * (level - 1) as f32
            } else {
                *unenchanted_chance
            };
            rng.next_f32() < chance
        }
        DynamicLootCondition::RandomChanceWithLooting {
            chance,
            looting_multiplier,
        } => {
            let level = attacker_enchantment_level(params, "minecraft:looting");
            let chance = *chance + (level as f32) * (*looting_multiplier);
            rng.next_f32() < chance
        }
        DynamicLootCondition::TableBonus {
            enchantment,
            chances,
        } => {
            let index = (tool_enchantment_level(params, enchantment).max(0) as usize)
                .min(chances.len().saturating_sub(1));
            chances
                .get(index)
                .is_some_and(|chance| rng.next_f32() < *chance)
        }
        DynamicLootCondition::AllOf(conditions) => conditions
            .iter()
            .all(|c| check_dynamic_condition(c, has_silk_touch, has_shears, params, rng)),
        DynamicLootCondition::AnyOf(conditions) => conditions
            .iter()
            .any(|c| check_dynamic_condition(c, has_silk_touch, has_shears, params, rng)),
        DynamicLootCondition::Inverted(cond) => {
            !check_dynamic_condition(cond, has_silk_touch, has_shears, params, rng)
        }
        DynamicLootCondition::EntityOnFire => params
            .is_on_fire
            .unwrap_or_else(|| params.this_entity.is_some_and(EntityBase::is_on_fire)),
        DynamicLootCondition::DirectAttackerWeaponEnchantment(tag) => {
            direct_attacker_weapon_has_enchantment(params, tag)
        }
        DynamicLootCondition::DamageSourceProperties(predicate) => {
            predicates::matches_damage_source(predicate, params)
        }
        DynamicLootCondition::TimeCheck { value, period } => {
            predicates::matches_time(value, *period, params)
        }
        DynamicLootCondition::ValueCheck { value, range } => {
            predicates::matches_value(*value, range, params, rng)
        }
        DynamicLootCondition::Reference(name) => {
            evaluate_predicate_with(name, params, rng).unwrap_or(false)
        }
    }
}

fn check_condition(
    cond: LootCondition,
    has_silk_touch: bool,
    has_shears: bool,
    params: &LootContextParameters,
    rng: &mut dyn RandomImpl,
) -> bool {
    match cond {
        LootCondition::None => true,
        LootCondition::Never => false,
        LootCondition::LocationCheck { offset, predicate } => {
            predicates::matches_location(offset, predicate, params)
        }
        LootCondition::MatchBlock(predicate) => predicates::matches_block(predicate, params),
        LootCondition::MatchTool(predicate) => predicates::matches_tool(predicate, params),
        LootCondition::WeatherCheck {
            raining,
            thundering,
        } => weather_matches(params, raining, thundering),
        LootCondition::EnchantmentActiveCheck { active } => {
            params.enchantment_active == Some(active)
        }
        LootCondition::EntityProperties { target, predicate } => {
            predicates::matches_entity(target, predicate, params)
        }
        LootCondition::DamageSourceTag { tag, expected } => params
            .damage_type
            .is_some_and(|damage| damage.is_tagged_with(tag) == Some(expected)),
        LootCondition::Inverted(condition) => {
            !check_condition(*condition, has_silk_touch, has_shears, params, rng)
        }
        LootCondition::SilkTouch => has_silk_touch,
        LootCondition::NoSilkTouch => !has_silk_touch,
        LootCondition::Shears => has_shears,
        LootCondition::SilkTouchOrShears => has_silk_touch || has_shears,
        LootCondition::NoSilkTouchOrShears => !has_silk_touch && !has_shears,
        LootCondition::KilledByPlayer => params.killed_by_player.unwrap_or(false),
        LootCondition::SurvivesExplosion => params
            .explosion_radius
            .is_none_or(|radius| rng.next_f32() <= 1.0 / radius),
        LootCondition::RandomChance { chance } => rng.next_f32() < chance,
        LootCondition::RandomChanceWithEnchantmentLevel {
            base,
            per_level_above_first,
        } => rng.next_f32() < enchantment_level_chance(base, per_level_above_first, params),
        LootCondition::RandomChanceWithEnchantedBonus {
            enchantment,
            unenchanted_chance,
            enchanted_chance_base,
            enchanted_chance_per_level_above_first,
        } => {
            let level = attacker_enchantment_level(params, enchantment);
            let chance = if level > 0 {
                enchanted_chance_base + enchanted_chance_per_level_above_first * (level - 1) as f32
            } else {
                unenchanted_chance
            };
            rng.next_f32() < chance
        }
        LootCondition::RandomChanceWithLooting {
            chance,
            looting_multiplier,
        } => {
            let level = attacker_enchantment_level(params, "minecraft:looting");
            let chance = chance + (level as f32) * looting_multiplier;
            rng.next_f32() < chance
        }
        LootCondition::TableBonus {
            enchantment,
            chances,
        } => {
            let index = (tool_enchantment_level(params, enchantment).max(0) as usize)
                .min(chances.len().saturating_sub(1));
            chances
                .get(index)
                .is_some_and(|chance| rng.next_f32() < *chance)
        }
        LootCondition::AllOf(conditions) => conditions
            .iter()
            .all(|c| check_condition(*c, has_silk_touch, has_shears, params, rng)),
        LootCondition::AnyOf(conditions) => conditions
            .iter()
            .any(|c| check_condition(*c, has_silk_touch, has_shears, params, rng)),
        LootCondition::EntityOnFire => params
            .is_on_fire
            .unwrap_or_else(|| params.this_entity.is_some_and(EntityBase::is_on_fire)),
        LootCondition::DirectAttackerWeaponEnchantment(tag) => {
            direct_attacker_weapon_has_enchantment(params, tag)
        }
        LootCondition::DamageSourceProperties(predicate) => {
            predicates::matches_damage_source(predicate, params)
        }
        LootCondition::TimeCheck { value, period } => {
            predicates::matches_time(value, period, params)
        }
        LootCondition::ValueCheck { value, range } => {
            predicates::matches_value(value, range, params, rng)
        }
        LootCondition::Reference(name) => {
            evaluate_predicate_with(name, params, rng).unwrap_or(false)
        }
    }
}

#[must_use]
pub fn test_loot_condition(condition: LootCondition, params: &LootContextParameters<'_>) -> bool {
    let has_silk_touch = params
        .tool
        .as_ref()
        .is_some_and(|tool| tool.get_enchantment_level(&puffkin_data::Enchantment::SILK_TOUCH) > 0);
    let has_shears = params
        .tool
        .as_ref()
        .is_some_and(|tool| tool.item.id == puffkin_data::item::Item::SHEARS.id);
    check_condition(
        condition,
        has_silk_touch,
        has_shears,
        params,
        &mut level_random(params),
    )
}

pub(crate) fn level_random(params: &LootContextParameters<'_>) -> Arc<RandomSource> {
    params.world.map_or_else(
        || Arc::new(RandomSource::default()),
        |world| world.random().clone(),
    )
}

/// Vanilla `LootContext.Builder.create`: a seed of 0 means the sequence of the table, and without
/// one the random of the level.
fn loot_random(
    handle: &LootTableHandle,
    seed: i64,
    params: &LootContextParameters<'_>,
) -> Box<dyn RandomImpl> {
    if seed != 0 {
        return Box::new(LegacyRand::from_seed(seed as u64));
    }
    if let Some(sequence) = handle.random_sequence()
        && let Some(server) = params.world.and_then(|world| world.server.upgrade())
    {
        return Box::new(SequenceRandom::new(server, sequence.clone()));
    }
    Box::new(level_random(params))
}

fn apply_bonus_formula(
    base_count: i32,
    bonus: LootBonusFormula,
    fortune_level: i32,
    rng: &mut dyn RandomImpl,
) -> i32 {
    match bonus {
        LootBonusFormula::OreDrops => {
            if fortune_level > 0 {
                let bonus = (rng.next_bounded_i32(fortune_level + 2) - 1).max(0);
                base_count * (bonus + 1)
            } else {
                base_count
            }
        }
        LootBonusFormula::UniformBonusCount(bonus_multiplier) => {
            let bound = fortune_level
                .saturating_mul(bonus_multiplier)
                .saturating_add(1);
            if bound > 0 {
                base_count.saturating_add(rng.next_bounded_i32(bound))
            } else {
                base_count
            }
        }
        LootBonusFormula::BinomialWithBonusCount { extra, probability } => {
            let n = fortune_level + extra;
            let mut bonus_count = 0;
            for _ in 0..n {
                if rng.next_f32() < probability {
                    bonus_count += 1;
                }
            }
            base_count + bonus_count
        }
    }
}

#[must_use]
pub fn generate_loot(table: &LootTable, seed: i64) -> Vec<ItemStack> {
    generate_loot_with_context(table, seed, &LootContextParameters::default())
}
#[must_use]
pub fn generate_loot_with_context(
    table: &LootTable,
    seed: i64,
    params: &LootContextParameters<'_>,
) -> Vec<ItemStack> {
    generation::generate(generation::Table::Static(table), seed, params)
}
pub use generate_loot as generate_chest_loot;
#[must_use]
pub fn generate_dynamic_loot(table: &DynamicLootTable, seed: i64) -> Vec<ItemStack> {
    generate_dynamic_loot_with_context(table, seed, &LootContextParameters::default())
}
#[must_use]
pub fn generate_dynamic_loot_with_context(
    table: &DynamicLootTable,
    seed: i64,
    params: &LootContextParameters<'_>,
) -> Vec<ItemStack> {
    generation::generate(generation::Table::Dynamic(table), seed, params)
}

/// A handle to either a compile-time static loot table or a datapack dynamic loot table.
#[derive(Clone, Debug)]
pub enum LootTableHandle {
    /// Every bundled table uses its own ID as random sequence.
    Static(&'static LootTable, Identifier),
    Dynamic(Arc<DynamicLootTable>),
}

impl From<Arc<DynamicLootTable>> for LootTableHandle {
    fn from(t: Arc<DynamicLootTable>) -> Self {
        Self::Dynamic(t)
    }
}

impl LootTableHandle {
    #[must_use]
    pub fn generate_loot(&self, seed: i64) -> Vec<ItemStack> {
        self.generate_loot_with_context(seed, &LootContextParameters::default())
    }

    #[must_use]
    pub fn generate_loot_with_context(
        &self,
        seed: i64,
        params: &LootContextParameters,
    ) -> Vec<ItemStack> {
        generate_loot_from_handle(self, seed, params)
    }

    fn random_sequence(&self) -> Option<&Identifier> {
        match self {
            Self::Static(_, id) => Some(id),
            Self::Dynamic(table) => table.random_sequence.as_ref(),
        }
    }

    fn table(&self) -> generation::Table<'_> {
        match self {
            Self::Static(table, _) => generation::Table::Static(table),
            Self::Dynamic(table) => generation::Table::Dynamic(table),
        }
    }
}

thread_local! {
    static ACTIVE_PREDICATES: std::cell::RefCell<std::collections::HashSet<String>> =
        std::cell::RefCell::new(std::collections::HashSet::new());
}

struct PredicateGuard(String);

impl Drop for PredicateGuard {
    fn drop(&mut self) {
        ACTIVE_PREDICATES.with(|set| {
            set.borrow_mut().remove(&self.0);
        });
    }
}

#[must_use]
pub fn evaluate_predicate(predicate_name: &str, params: &LootContextParameters<'_>) -> bool {
    evaluate_known_predicate(predicate_name, params).unwrap_or(false)
}

/// Evaluates a predicate, or returns `None` if there is none with this name.
#[must_use]
pub fn evaluate_known_predicate(
    predicate_name: &str,
    params: &LootContextParameters<'_>,
) -> Option<bool> {
    evaluate_predicate_with(predicate_name, params, &mut level_random(params))
}

fn evaluate_predicate_with(
    predicate_name: &str,
    params: &LootContextParameters<'_>,
    rng: &mut dyn RandomImpl,
) -> Option<bool> {
    let full_key = if predicate_name.contains(':') {
        predicate_name.to_string()
    } else {
        format!("minecraft:{predicate_name}")
    };
    let inserted = ACTIVE_PREDICATES.with(|set| set.borrow_mut().insert(full_key.clone()));
    if !inserted {
        tracing::warn!("Recursive loot predicate evaluation detected for '{full_key}'");
        return Some(false);
    }
    let _guard = PredicateGuard(full_key.clone());

    if let Some(world) = params.world
        && let Some(server) = world.server.upgrade()
        && let Some(val) = server
            .datapack_manager
            .get_predicate(&full_key)
            .or_else(|| server.datapack_manager.get_predicate(predicate_name))
    {
        return Some(evaluate_predicate_value_with(&val, params, rng));
    }
    puffkin_data::loot_table::get_loot_predicate(&full_key)
        .or_else(|| puffkin_data::loot_table::get_loot_predicate(predicate_name))
        .map(|val| evaluate_predicate_value_with(val, params, rng))
}

#[must_use]
pub fn evaluate_predicate_value(
    value: &serde_json::Value,
    params: &LootContextParameters<'_>,
) -> bool {
    evaluate_predicate_value_with(value, params, &mut level_random(params))
}

fn evaluate_predicate_value_with(
    value: &serde_json::Value,
    params: &LootContextParameters<'_>,
    rng: &mut dyn RandomImpl,
) -> bool {
    puffkin_util::loot_table::parser::parse_condition_with_predicates(value, &|name| {
        puffkin_data::loot_table::get_loot_predicate(name).cloned()
    })
    .map_or_else(
        || {
            value.is_object()
                && params.this_entity.is_some()
                && predicates::matches_entity(LootEntityTarget::This, value, params)
        },
        |cond| {
            let has_silk_touch = params.tool.as_ref().is_some_and(|tool| {
                tool.get_enchantment_level(&puffkin_data::Enchantment::SILK_TOUCH) > 0
            });
            let has_shears = params
                .tool
                .as_ref()
                .is_some_and(|tool| tool.item.id == puffkin_data::item::Item::SHEARS.id);
            check_dynamic_condition(&cond, has_silk_touch, has_shears, params, rng)
        },
    )
}

/// The loot tables for the death of an entity: that of a pack's mob, if it has one, and that of the
/// game.
pub fn death_loot_tables(entity_type: &EntityType) -> impl Iterator<Item = String> + use<> {
    let own = entity_type.custom.and_then(|mob| {
        let (namespace, path) = mob.name.split_once(':')?;
        Some(format!("{namespace}:entities/{path}"))
    });
    let of_game = format!("minecraft:entities/{}", entity_type.resource_name);
    own.into_iter().chain([of_game])
}

#[must_use]
pub fn get_loot_table(key: &str) -> Option<LootTableHandle> {
    let id = Identifier::parse(key).ok()?;
    puffkin_data::loot_table::get_loot_table(&id.to_string())
        .map(|table| LootTableHandle::Static(table, id))
}

/// Vanilla `LootTable.getRandomItems`. A `seed` of 0 rolls with the random sequence of the table.
#[must_use]
pub fn generate_loot_from_handle(
    handle: &LootTableHandle,
    seed: i64,
    params: &LootContextParameters,
) -> Vec<ItemStack> {
    generation::generate_with_random(
        handle.table(),
        &mut *loot_random(handle, seed, params),
        params,
    )
}

/// Vanilla `LootTable.getRandomItems` with a given random source.
#[must_use]
pub fn generate_loot_with_random(
    handle: &LootTableHandle,
    mut random: &RandomSource,
    params: &LootContextParameters<'_>,
) -> Vec<ItemStack> {
    generation::generate_with_random(handle.table(), &mut random, params)
}

/// Rolled loot for a container. The same random source also decides where the items go.
pub struct ContainerLoot {
    items: Vec<ItemStack>,
    random: Box<dyn RandomImpl>,
}

impl From<Vec<ItemStack>> for ContainerLoot {
    fn from(items: Vec<ItemStack>) -> Self {
        Self {
            items,
            random: Box::<Arc<RandomSource>>::default(),
        }
    }
}

impl ContainerLoot {
    #[must_use]
    pub fn empty() -> Self {
        Vec::new().into()
    }

    /// Places the loot into the empty slots of `slots`. Occupied slots stay.
    pub fn place_in_slots(self, slots: &mut [ItemStack]) {
        let empty_slots = slots
            .iter()
            .enumerate()
            .filter(|(_, stack)| stack.is_empty())
            .map(|(slot, _)| slot)
            .collect();
        self.place(empty_slots, |slot, item| slots[slot] = item);
    }

    /// Vanilla `LootTable.fill` placement: shuffled empty slots, split stacks, last slot first.
    fn place(self, mut empty_slots: Vec<usize>, mut set: impl FnMut(usize, ItemStack)) {
        let Self { items, mut random } = self;
        shuffle(&mut empty_slots, &mut *random);
        for item in shuffle_and_split_items(items, empty_slots.len(), &mut *random) {
            let Some(slot) = empty_slots.pop() else {
                tracing::warn!("Tried to over-fill a container");
                return;
            };
            set(slot, item);
        }
    }
}

/// The first half of vanilla `LootTable.fill`. [`ContainerLoot`] does the second one, so that the
/// container is not locked while the table is rolled.
#[must_use]
pub fn generate_container_loot(
    handle: &LootTableHandle,
    seed: i64,
    params: &LootContextParameters<'_>,
) -> ContainerLoot {
    let mut random = loot_random(handle, seed, params);
    let items = generation::generate_with_random(handle.table(), &mut *random, params);
    ContainerLoot { items, random }
}

/// Vanilla `RandomizableContainer.unpackLootTable` lock protocol for concurrent containers.
///
/// Takes the pending loot-table key so another unpack cannot run, runs `generate` with neither
/// chest lock held, then places into still-empty slots so concurrent inserts stay.
pub fn unpack_loot_into_slots<const N: usize>(
    loot_table: &std::sync::Mutex<Option<String>>,
    seed: i64,
    items: &std::sync::RwLock<[ItemStack; N]>,
    generate: impl FnOnce(String, i64) -> ContainerLoot,
) -> Option<String> {
    let key = {
        let mut loot = loot_table
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        loot.take()?
    };
    let generated = generate(key.clone(), seed);
    let mut slots = items
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    generated.place_in_slots(&mut *slots);
    Some(key)
}

pub fn fill_chest_inventory_handle(
    inventory: &Arc<dyn puffkin_inventory::Inventory>,
    handle: &LootTableHandle,
    seed: i64,
    params: &LootContextParameters<'_>,
) {
    let loot = generate_container_loot(handle, seed, params);
    let empty_slots = (0..inventory.size())
        .filter(|&slot| inventory.get_stack(slot).is_empty())
        .collect();
    loot.place(empty_slots, |slot, item| inventory.set_stack(slot, item));
}

/// Vanilla `Mth.nextInt`, which draws nothing for an empty range.
fn next_int(random: &mut dyn RandomImpl, min: i32, max: i32) -> i32 {
    if min >= max {
        return min;
    }
    random.next_inbetween_i32(min, max)
}

/// Vanilla `Util.shuffle`.
fn shuffle<T>(items: &mut [T], random: &mut dyn RandomImpl) {
    for i in (1..items.len()).rev() {
        items.swap(i, random.next_bounded_i32(i as i32 + 1) as usize);
    }
}

fn shuffle_and_split_items(
    items: Vec<ItemStack>,
    available_slots: usize,
    random: &mut dyn RandomImpl,
) -> Vec<ItemStack> {
    let (mut splittable, mut result): (Vec<_>, Vec<_>) = items
        .into_iter()
        .filter(|stack| !stack.is_empty())
        .partition(|stack| stack.item_count > 1);

    while available_slots > result.len() + splittable.len() && !splittable.is_empty() {
        let index = next_int(random, 0, splittable.len() as i32 - 1) as usize;
        let mut stack = splittable.remove(index);

        let count = i32::from(stack.item_count);
        let split_off = next_int(random, 1, count / 2);
        stack.item_count = (count - split_off) as u8;
        let mut copy = stack.clone();
        copy.item_count = split_off as u8;

        if stack.item_count > 1 && random.next_bool() {
            splittable.push(stack);
        } else {
            result.push(stack);
        }
        if copy.item_count > 1 && random.next_bool() {
            splittable.push(copy);
        } else {
            result.push(copy);
        }
    }

    result.extend(splittable);
    shuffle(&mut result, random);
    result
}

pub fn add_stew_effect(
    stack: &mut ItemStack,
    effect: &puffkin_data::effect::StatusEffect,
    duration: i32,
) {
    use puffkin_data::data_component_impl::{SuspiciousStewEffect, SuspiciousStewEffectsImpl};
    let duration = if effect.instantaneous {
        duration
    } else {
        duration * 20
    };
    if let Some(effects) = stack.get_data_component_mut::<SuspiciousStewEffectsImpl>() {
        effects.effects.to_mut().push(SuspiciousStewEffect {
            effect: effect.minecraft_name.into(),
            duration,
        });
    }
}

#[cfg(test)]
mod tests;
