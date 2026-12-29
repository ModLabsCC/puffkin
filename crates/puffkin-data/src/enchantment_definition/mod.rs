//! What an enchantment is, and the registry of them. The built-in ones are generated; data
//! packs and plugins add more.

mod parse;

use std::hash::{Hash, Hasher};
use std::slice::Iter;
use std::sync::Arc;

use arc_swap::ArcSwapOption;
use puffkin_util::loot_table::LootCondition;
use puffkin_util::math::float_provider::FloatProvider;
use puffkin_util::math::vector3::Vector3;
use puffkin_util::random::{RandomImpl, RandomSource};
use puffkin_util::text::TextComponent;
use puffkin_util::text::color::{Color, NamedColor};
use serde::{Deserialize, Serialize};

use crate::attributes::Attributes;
use crate::block_state::BlockState;
use crate::damage::DamageType;
use crate::data_component_impl::{EnchantmentsImpl, Operation};
use crate::game_event::GameEvent;
use crate::item::Item;
use crate::loaded_tags::HolderSet;
use crate::particle::Particle;
use crate::sound::Sound;
use crate::tag::{self, RegistryKey, Taggable};

/// Serde takes a field written as `&str` for borrowed input.
type Str = &'static str;

/// Vanilla `LevelBasedValue`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(remote = "Self", tag = "type", rename_all = "snake_case")]
pub enum LevelBasedValue {
    /// Written as a bare number.
    #[serde(skip)]
    Constant(f32),
    Linear {
        base: f32,
        per_level_above_first: f32,
    },
    Clamped {
        #[serde(deserialize_with = "parse::leak")]
        value: &'static Self,
        min: f32,
        max: f32,
    },
    Fraction {
        #[serde(deserialize_with = "parse::leak")]
        numerator: &'static Self,
        #[serde(deserialize_with = "parse::leak")]
        denominator: &'static Self,
    },
    LevelsSquared {
        added: f32,
    },
    Exponent {
        #[serde(deserialize_with = "parse::leak")]
        base: &'static Self,
        #[serde(deserialize_with = "parse::leak")]
        power: &'static Self,
    },
    Lookup {
        #[serde(deserialize_with = "parse::leak_list")]
        values: &'static [f32],
        #[serde(deserialize_with = "parse::leak")]
        fallback: &'static Self,
    },
}

impl LevelBasedValue {
    #[must_use]
    pub fn calculate(&self, level: i32) -> f32 {
        match self {
            Self::Constant(value) => *value,
            Self::Linear {
                base,
                per_level_above_first,
            } => base + (level.max(1) - 1) as f32 * per_level_above_first,
            Self::Clamped { value, min, max } => value.calculate(level).clamp(*min, *max),
            Self::Fraction {
                numerator,
                denominator,
            } => {
                let denominator = denominator.calculate(level);
                if denominator == 0.0 {
                    0.0
                } else {
                    numerator.calculate(level) / denominator
                }
            }
            Self::LevelsSquared { added } => ((level * level) as f32) + added,
            Self::Exponent { base, power } => {
                f64::from(base.calculate(level)).powf(f64::from(power.calculate(level))) as f32
            }
            Self::Lookup { values, fallback } => {
                let index = (level - 1) as usize;
                values
                    .get(index)
                    .copied()
                    .unwrap_or_else(|| fallback.calculate(level))
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EnchantmentTarget {
    Attacker,
    DamagingEntity,
    Victim,
}

#[derive(Clone, Debug, Deserialize)]
pub struct TargetedConditionalEffect<T> {
    pub enchanted: Option<EnchantmentTarget>,
    pub affected: Option<EnchantmentTarget>,
    pub effect: T,
    #[serde(default, deserialize_with = "parse::requirements")]
    pub requirements: Option<LootCondition>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ConditionalEffect<T> {
    pub effect: T,
    #[serde(default, deserialize_with = "parse::requirements")]
    pub requirements: Option<LootCondition>,
}

/// Vanilla `DamageImmunity`: only its conditions matter.
#[derive(Clone, Copy, Debug, Deserialize)]
#[expect(clippy::empty_structs_with_brackets, reason = "packs write it as {}")]
pub struct DamageImmunity {}

/// Vanilla `BlockPredicate`, as far as the effects support it.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(remote = "Self", tag = "type", rename_all = "snake_case")]
pub enum EffectBlockPredicate {
    MatchingBlockTag {
        #[serde(default)]
        offset: Vector3<i32>,
        #[serde(deserialize_with = "parse::block_tag")]
        tag: HolderSet,
    },
    MatchingBlocks {
        #[serde(default)]
        offset: Vector3<i32>,
        #[serde(deserialize_with = "parse::blocks")]
        blocks: HolderSet,
    },
    MatchingFluids {
        #[serde(default)]
        offset: Vector3<i32>,
        #[serde(deserialize_with = "parse::fluids")]
        fluids: HolderSet,
        #[serde(default, rename = "state", deserialize_with = "parse::source_only")]
        source_only: bool,
    },
    Replaceable {
        #[serde(default)]
        offset: Vector3<i32>,
    },
    Unobstructed {
        #[serde(default)]
        offset: Vector3<i32>,
    },
    AnyOf {
        #[serde(deserialize_with = "parse::leak_list")]
        predicates: &'static [Self],
    },
    AllOf {
        #[serde(deserialize_with = "parse::leak_list")]
        predicates: &'static [Self],
    },
    Not {
        #[serde(deserialize_with = "parse::leak")]
        predicate: &'static Self,
    },
    True,
}

/// Vanilla `EnchantmentEntityEffect` and `EnchantmentLocationBasedEffect`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(remote = "Self", tag = "type", rename_all = "snake_case")]
pub enum EnchantmentEntityEffect {
    Attribute {
        #[serde(deserialize_with = "parse::identifier")]
        id: Str,
        #[serde(deserialize_with = "parse::attribute")]
        attribute: &'static Attributes,
        amount: LevelBasedValue,
        #[serde(deserialize_with = "parse::operation")]
        operation: Operation,
    },
    Ignite {
        duration: LevelBasedValue,
    },
    DamageEntity {
        min_damage: LevelBasedValue,
        max_damage: LevelBasedValue,
        #[serde(deserialize_with = "parse::damage_type")]
        damage_type: Option<&'static DamageType>,
    },
    ChangeItemDamage {
        amount: LevelBasedValue,
    },
    PlaySound {
        #[serde(rename = "sound", deserialize_with = "parse::sound_names")]
        sounds: &'static [&'static str],
        #[serde(deserialize_with = "parse::volume")]
        volume: FloatProvider,
        #[serde(deserialize_with = "parse::pitch")]
        pitch: FloatProvider,
    },
    ReplaceBlock {
        #[serde(default)]
        offset: Vector3<i32>,
        predicate: Option<EffectBlockPredicate>,
        #[serde(deserialize_with = "parse::block_state")]
        block_state: &'static BlockState,
        #[serde(default, deserialize_with = "parse::game_event")]
        trigger_game_event: Option<GameEvent>,
    },
    SetBlockProperties {
        #[serde(deserialize_with = "parse::properties")]
        properties: &'static [(&'static str, &'static str)],
        #[serde(default)]
        offset: Vector3<i32>,
        #[serde(default, deserialize_with = "parse::game_event")]
        trigger_game_event: Option<GameEvent>,
    },
    ReplaceDisk {
        radius: LevelBasedValue,
        height: LevelBasedValue,
        #[serde(default)]
        offset: Vector3<i32>,
        predicate: Option<EffectBlockPredicate>,
        #[serde(deserialize_with = "parse::block_state")]
        block_state: &'static BlockState,
        #[serde(default, deserialize_with = "parse::game_event")]
        trigger_game_event: Option<GameEvent>,
    },
    SummonEntity {
        #[serde(rename = "entity", deserialize_with = "parse::entity_types")]
        entity_types: HolderSet,
        #[serde(default)]
        join_team: bool,
    },
    SpawnParticles {
        #[serde(deserialize_with = "parse::particle")]
        particle: Particle,
        horizontal_position: PositionSource,
        vertical_position: PositionSource,
        horizontal_velocity: VelocitySource,
        vertical_velocity: VelocitySource,
        #[serde(default = "parse::zero")]
        speed: FloatProvider,
    },
    RunFunction {
        #[serde(deserialize_with = "parse::identifier")]
        function: Str,
    },
    ApplyExhaustion {
        amount: LevelBasedValue,
    },
    ApplyImpulse {
        direction: Vector3<f64>,
        coordinate_scale: Vector3<f64>,
        magnitude: LevelBasedValue,
    },
    ApplyMobEffect {
        #[serde(deserialize_with = "parse::status_effects")]
        to_apply: HolderSet,
        min_duration: LevelBasedValue,
        max_duration: LevelBasedValue,
        min_amplifier: LevelBasedValue,
        max_amplifier: LevelBasedValue,
    },
    Explode {
        #[serde(default)]
        attribute_to_user: bool,
        #[serde(default, deserialize_with = "parse::damage_type")]
        damage_type: Option<&'static DamageType>,
        knockback_multiplier: Option<LevelBasedValue>,
        #[serde(default, deserialize_with = "parse::immune_blocks")]
        immune_blocks: Option<HolderSet>,
        #[serde(default)]
        offset: Vector3<f64>,
        radius: LevelBasedValue,
        #[serde(default)]
        create_fire: bool,
        #[serde(deserialize_with = "parse::block_interaction")]
        block_interaction: Str,
        #[serde(default, deserialize_with = "parse::some_particle")]
        small_particle: Option<Particle>,
        #[serde(default, deserialize_with = "parse::some_particle")]
        large_particle: Option<Particle>,
        #[serde(default, deserialize_with = "parse::sound")]
        sound: Option<Sound>,
    },
    AllOf {
        #[serde(deserialize_with = "parse::leak_list")]
        effects: &'static [Self],
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PositionSourceType {
    #[default]
    EntityPosition,
    InBoundingBox,
}

impl PositionSourceType {
    #[must_use]
    pub fn get_coordinate(
        self,
        position: f64,
        center: f64,
        bounding_box_span: f32,
        random: &mut impl RandomImpl,
    ) -> f64 {
        match self {
            Self::EntityPosition => position,
            Self::InBoundingBox => {
                let random_offset = f64::from(random.next_f32()) - 0.5;
                center + random_offset * f64::from(bounding_box_span)
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(remote = "Self")]
pub struct PositionSource {
    #[serde(rename = "type")]
    pub source_type: PositionSourceType,
    #[serde(default)]
    pub offset: f32,
    #[serde(default = "parse::one")]
    pub scale: f32,
}

impl PositionSource {
    #[must_use]
    pub const fn new(source_type: PositionSourceType, offset: f32, scale: f32) -> Self {
        Self {
            source_type,
            offset,
            scale,
        }
    }

    #[must_use]
    pub const fn offset_from_entity_position(offset: f32) -> Self {
        Self::new(PositionSourceType::EntityPosition, offset, 1.0)
    }

    #[must_use]
    pub const fn in_bounding_box() -> Self {
        Self::new(PositionSourceType::InBoundingBox, 0.0, 1.0)
    }

    #[must_use]
    pub fn get_coordinate(
        &self,
        position: f64,
        center: f64,
        bounding_box_span: f32,
        random: &mut impl RandomImpl,
    ) -> f64 {
        self.source_type
            .get_coordinate(position, center, bounding_box_span * self.scale, random)
            + f64::from(self.offset)
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct VelocitySource {
    #[serde(default)]
    pub movement_scale: f32,
    #[serde(default = "parse::zero")]
    pub base: FloatProvider,
}

impl VelocitySource {
    #[must_use]
    pub const fn new(movement_scale: f32, base: FloatProvider) -> Self {
        Self {
            movement_scale,
            base,
        }
    }

    #[must_use]
    pub const fn movement_scaled(scale: f32) -> Self {
        Self::new(scale, FloatProvider::Constant(0.0))
    }

    #[must_use]
    pub const fn fixed_velocity(provider: FloatProvider) -> Self {
        Self::new(0.0, provider)
    }

    pub fn get_velocity(&self, movement: f64, random: &mut impl RandomImpl) -> f64 {
        f64::from(self.movement_scale).mul_add(movement, f64::from(self.base.get(random)))
    }
}

/// Vanilla `EnchantmentValueEffect`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(remote = "Self", tag = "type", rename_all = "snake_case")]
pub enum EnchantmentValueEffect {
    Add {
        value: LevelBasedValue,
    },
    Multiply {
        factor: LevelBasedValue,
    },
    Set {
        value: LevelBasedValue,
    },
    RemoveBinomial {
        chance: LevelBasedValue,
    },
    Exponential {
        base: LevelBasedValue,
        exponent: LevelBasedValue,
    },
    AllOf {
        #[serde(deserialize_with = "parse::leak_list")]
        effects: &'static [Self],
    },
}

impl EnchantmentValueEffect {
    #[must_use]
    pub fn process(&self, level: i32, value: f32, random: &RandomSource) -> f32 {
        match self {
            Self::Add { value: added } => value + added.calculate(level),
            Self::Multiply { factor } => value * factor.calculate(level),
            Self::Set { value } => value.calculate(level),
            Self::RemoveBinomial { chance } => {
                let chance = chance.calculate(level);
                let removed = value * chance;
                let kept = value * (1.0 - chance);
                let removed = if value > 128.0 && removed >= 20.0 && kept >= 20.0 {
                    let deviation = f64::from(removed * (1.0 - chance)).sqrt();
                    let removed = f64::from(removed).floor() + random.next_gaussian() * deviation;
                    (removed.round() as i32).clamp(0, value as i32)
                } else {
                    (0..value.ceil() as i32)
                        .filter(|_| random.next_f32() < chance)
                        .count() as i32
                };
                value - removed as f32
            }
            Self::Exponential { base, exponent } => {
                let base = f64::from(base.calculate(level));
                (f64::from(value) * base.powf(f64::from(exponent.calculate(level)))) as f32
            }
            Self::AllOf { effects } => effects
                .iter()
                .fold(value, |value, effect| effect.process(level, value, random)),
        }
    }
}

/// Vanilla `EnchantmentEffectComponents`. The names have no `minecraft:` here.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EnchantmentEffects {
    #[serde(deserialize_with = "parse::leak_list")]
    pub projectile_spawned: &'static [ConditionalEffect<EnchantmentEntityEffect>],
    #[serde(deserialize_with = "parse::leak_list")]
    pub post_attack: &'static [TargetedConditionalEffect<EnchantmentEntityEffect>],
    #[serde(deserialize_with = "parse::leak_list")]
    pub post_piercing_attack: &'static [ConditionalEffect<EnchantmentEntityEffect>],
    #[serde(deserialize_with = "parse::leak_list")]
    pub projectile_count: &'static [ConditionalEffect<EnchantmentValueEffect>],
    #[serde(deserialize_with = "parse::leak_list")]
    pub projectile_spread: &'static [ConditionalEffect<EnchantmentValueEffect>],
    #[serde(deserialize_with = "parse::leak_list")]
    pub projectile_piercing: &'static [ConditionalEffect<EnchantmentValueEffect>],
    #[serde(deserialize_with = "parse::leak_list")]
    pub ammo_use: &'static [ConditionalEffect<EnchantmentValueEffect>],
    #[serde(deserialize_with = "parse::leak_list")]
    pub damage: &'static [ConditionalEffect<EnchantmentValueEffect>],
    #[serde(deserialize_with = "parse::leak_list")]
    pub knockback: &'static [ConditionalEffect<EnchantmentValueEffect>],
    #[serde(deserialize_with = "parse::leak_list")]
    pub armor_effectiveness: &'static [ConditionalEffect<EnchantmentValueEffect>],
    #[serde(deserialize_with = "parse::leak_list")]
    pub damage_protection: &'static [ConditionalEffect<EnchantmentValueEffect>],
    #[serde(deserialize_with = "parse::leak_list")]
    pub damage_immunity: &'static [ConditionalEffect<DamageImmunity>],
    #[serde(deserialize_with = "parse::leak_list")]
    pub hit_block: &'static [ConditionalEffect<EnchantmentEntityEffect>],
    #[serde(deserialize_with = "parse::leak_list")]
    pub item_damage: &'static [ConditionalEffect<EnchantmentValueEffect>],
    #[serde(deserialize_with = "parse::leak_list")]
    pub equipment_drops: &'static [TargetedConditionalEffect<EnchantmentValueEffect>],
    #[serde(deserialize_with = "parse::leak_list")]
    pub fishing_time_reduction: &'static [ConditionalEffect<EnchantmentValueEffect>],
    #[serde(deserialize_with = "parse::leak_list")]
    pub fishing_luck_bonus: &'static [ConditionalEffect<EnchantmentValueEffect>],
    #[serde(deserialize_with = "parse::leak_list")]
    pub block_experience: &'static [ConditionalEffect<EnchantmentValueEffect>],
    #[serde(deserialize_with = "parse::leak_list")]
    pub mob_experience: &'static [ConditionalEffect<EnchantmentValueEffect>],
    #[serde(deserialize_with = "parse::leak_list")]
    pub repair_with_xp: &'static [ConditionalEffect<EnchantmentValueEffect>],
    #[serde(deserialize_with = "parse::leak_list")]
    pub smash_damage_per_fallen_block: &'static [ConditionalEffect<EnchantmentValueEffect>],
    #[serde(deserialize_with = "parse::leak_list")]
    pub trident_return_acceleration: &'static [ConditionalEffect<EnchantmentValueEffect>],
    pub trident_spin_attack_strength: Option<EnchantmentValueEffect>,
    pub crossbow_charge_time: Option<EnchantmentValueEffect>,
    #[serde(deserialize_with = "parse::leak_list")]
    pub location_changed: &'static [ConditionalEffect<EnchantmentEntityEffect>],
    #[serde(deserialize_with = "parse::leak_list")]
    pub tick: &'static [ConditionalEffect<EnchantmentEntityEffect>],
    /// Attribute modifiers while the item is in one of the enchantment's slots.
    #[serde(deserialize_with = "parse::leak_list")]
    pub attributes: &'static [EnchantmentAttributeEffect],
    #[serde(deserialize_with = "parse::present")]
    pub prevent_armor_change: bool,
    #[serde(deserialize_with = "parse::present")]
    pub prevent_equipment_drop: bool,
}

/// Vanilla `EnchantmentAttributeEffect`: a modifier whose amount depends on the level.
#[derive(Clone, Debug, Deserialize)]
pub struct EnchantmentAttributeEffect {
    #[serde(deserialize_with = "parse::attribute")]
    pub attribute: &'static Attributes,
    /// Gets a `/<slot>` suffix per equipment slot, like vanilla's `idForSlot`.
    #[serde(deserialize_with = "parse::identifier")]
    pub id: Str,
    pub amount: LevelBasedValue,
    #[serde(deserialize_with = "parse::operation")]
    pub operation: Operation,
}

/// What players read as the enchantment's name.
#[derive(Clone, Copy, Debug)]
pub enum EnchantmentDescription {
    Translate(&'static str),
    Text(&'static TextComponent),
}

impl EnchantmentDescription {
    #[allow(deprecated)]
    #[must_use]
    pub fn to_text(self) -> TextComponent {
        match self {
            Self::Translate(key) => TextComponent::translate(key, []),
            Self::Text(text) => text.clone(),
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct Enchantment {
    #[serde(skip)]
    pub id: u8,
    /// With its namespace.
    #[serde(skip)]
    pub name: Str,
    /// Like `name`, but without `minecraft:`.
    #[serde(skip)]
    pub registry_key: Str,
    #[serde(deserialize_with = "parse::description")]
    pub description: EnchantmentDescription,
    pub anvil_cost: u32,
    #[serde(deserialize_with = "parse::items")]
    pub supported_items: HolderSet,
    #[serde(default, deserialize_with = "parse::some_items")]
    pub primary_items: Option<HolderSet>,
    /// Filled in by [`Self::parse`], which knows the ids of the other enchantments.
    #[serde(skip)]
    pub exclusive_set: Option<HolderSet>,
    #[serde(deserialize_with = "parse::range::<1, 255, _>")]
    pub max_level: i32,
    #[serde(deserialize_with = "parse::leak_list")]
    pub slots: &'static [AttributeModifierSlot],
    #[serde(deserialize_with = "parse::range::<1, 1024, _>")]
    pub weight: i32,
    pub min_cost: Cost,
    pub max_cost: Cost,
    #[serde(default, deserialize_with = "parse::effects")]
    pub effects: EnchantmentEffects,
}

#[derive(Clone, Copy, Debug, Deserialize)]
pub struct Cost {
    pub base: i32,
    pub per_level_above_first: i32,
}

impl Cost {
    #[must_use]
    pub const fn calculate(&self, level: i32) -> i32 {
        self.base + self.per_level_above_first * (level - 1)
    }
}

impl Taggable for Enchantment {
    fn tag_key() -> RegistryKey {
        RegistryKey::Enchantment
    }

    fn registry_key(&self) -> &str {
        self.registry_key
    }

    fn registry_id(&self) -> u16 {
        u16::from(self.id)
    }
}

impl PartialEq for Enchantment {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for Enchantment {}

impl Hash for Enchantment {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

#[derive(Debug, Clone, Hash, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AttributeModifierSlot {
    Any,
    MainHand,
    OffHand,
    Hand,
    Feet,
    Legs,
    Chest,
    Head,
    Armor,
    Body,
    Saddle,
}

/// The registry in use, by id. None: only the built-in enchantments.
static LOADED: ArcSwapOption<&'static [&'static Enchantment]> = ArcSwapOption::const_empty();

impl Enchantment {
    fn loaded() -> &'static [&'static Self] {
        LOADED.load().as_deref().copied().unwrap_or(Self::BUILT_IN)
    }

    /// Puts the registry of a load in use: the built-in enchantments, some of them maybe
    /// replaced, and then the added ones. Each has to be at the index of its id.
    pub fn load(enchantments: Vec<&'static Self>) {
        LOADED.store(Some(Arc::new(enchantments.leak())));
    }

    /// Every enchantment, by id.
    pub fn all() -> Iter<'static, &'static Self> {
        Self::loaded().iter()
    }

    /// By name, with or without `minecraft:`.
    #[must_use]
    pub fn from_name(name: &str) -> Option<&'static Self> {
        let key = name.strip_prefix("minecraft:").unwrap_or(name);
        Self::all()
            .find(|enchantment| enchantment.registry_key == key)
            .copied()
    }

    #[must_use]
    pub fn from_id(id: u8) -> Option<&'static Self> {
        Self::loaded().get(usize::from(id)).copied()
    }

    /// The enchantments in `set` as loaded, in its order.
    #[must_use]
    pub fn members(set: HolderSet) -> Vec<&'static Self> {
        set.ids()
            .iter()
            .filter_map(|&id| u8::try_from(id).ok().and_then(Self::from_id))
            .collect()
    }

    #[must_use]
    pub fn is_built_in(&self) -> bool {
        usize::from(self.id) < Self::BUILT_IN.len()
    }

    #[must_use]
    pub fn can_enchant(&self, item: &'static Item) -> bool {
        self.supported_items.contains(item.id)
    }

    #[must_use]
    pub fn is_primary_item(&self, item: &'static Item) -> bool {
        self.can_enchant(item)
            && self
                .primary_items
                .is_none_or(|primary| primary.contains(item.id))
    }

    #[must_use]
    pub fn are_compatible(&self, other: &Self) -> bool {
        let excludes = |one: &Self, other: &Self| {
            one.exclusive_set
                .is_some_and(|set| set.contains(other.registry_id()))
        };
        self != other && !excludes(self, other) && !excludes(other, self)
    }

    #[must_use]
    pub fn is_enchantment_compatible(&self, other: &EnchantmentsImpl) -> bool {
        other
            .enchantment
            .iter()
            .all(|(other, _)| self.are_compatible(other))
    }

    /// Vanilla `Enchantment.getFullname`.
    #[allow(deprecated)]
    #[must_use]
    pub fn get_fullname(&self, level: i32) -> TextComponent {
        let mut name = self.description.to_text();
        name.0.style.color.get_or_insert(Color::Named(
            if self.has_tag(&tag::Enchantment::MINECRAFT_CURSE) {
                NamedColor::Red
            } else {
                NamedColor::Gray
            },
        ));
        if level != 1 || self.max_level != 1 {
            name = name.add_text(" ").add_child(TextComponent::translate(
                format!("enchantment.level.{level}"),
                [],
            ));
        }
        name
    }

    #[must_use]
    pub const fn get_post_attack_effects(
        &self,
    ) -> &'static [TargetedConditionalEffect<EnchantmentEntityEffect>] {
        self.effects.post_attack
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn primary_items() {
        assert!(Enchantment::SHARPNESS.primary_items.is_some());
        assert!(Enchantment::SHARPNESS.is_primary_item(&Item::DIAMOND_SWORD));
        assert!(!Enchantment::SHARPNESS.is_primary_item(&Item::BOOK));
    }
}
