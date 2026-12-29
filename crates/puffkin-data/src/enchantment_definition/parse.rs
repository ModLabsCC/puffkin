//! Reads the definitions of data packs. Whatever a definition holds is leaked: enchantments
//! stay for as long as the server runs, and items refer to them.

use puffkin_util::identifier::Identifier;
use puffkin_util::loot_table::{LootCondition, parser::parse_condition};
use puffkin_util::math::float_provider::FloatProvider;
use puffkin_util::text::TextComponent;
use serde::Deserialize;
use serde::de::{DeserializeOwned, Deserializer, Error};
use serde_json::Value;

use super::{
    EffectBlockPredicate, Enchantment, EnchantmentDescription, EnchantmentEffects,
    EnchantmentEntityEffect, EnchantmentValueEffect, LevelBasedValue, PositionSource,
    PositionSourceType,
};
use crate::Block;
use crate::attributes::Attributes;
use crate::block_state::BlockState;
use crate::damage::DamageType;
use crate::data_component_impl::{IDSetContent, Operation};
use crate::effect::StatusEffect;
use crate::entity::EntityType;
use crate::fluid::Fluid;
use crate::game_event::GameEvent;
use crate::item::Item;
use crate::loaded_tags::HolderSet;
use crate::particle::Particle;
use crate::sound::Sound;
use crate::tag::RegistryKey;

impl Enchantment {
    /// Reads vanilla `Enchantment.DIRECT_CODEC`. `id_of` finds the id of another enchantment.
    /// Clients get the definition without the effects that only the server runs, and leave when
    /// they cannot read it. So nothing in the rest may pass that vanilla refuses.
    pub fn parse(
        id: u8,
        name: &str,
        definition: &Value,
        id_of: impl Fn(&str) -> Option<u16>,
    ) -> Result<Self, String> {
        let mut enchantment = Self::deserialize(definition).map_err(|error| error.to_string())?;
        enchantment.id = id;
        enchantment.name = name.to_owned().leak();
        enchantment.registry_key = enchantment
            .name
            .strip_prefix("minecraft:")
            .unwrap_or(enchantment.name);
        enchantment.exclusive_set = definition
            .get("exclusive_set")
            .map(|set| holder_set(RegistryKey::Enchantment, id_of, set))
            .transpose()?;
        enchantment.effects.check()?;
        Ok(enchantment)
    }
}

impl EnchantmentEffects {
    /// What the types do not rule out already.
    fn check(&self) -> Result<(), String> {
        if self
            .post_attack
            .iter()
            .any(|effect| effect.enchanted.is_none() || effect.affected.is_none())
        {
            return Err("`post_attack` needs `enchanted` and `affected`".to_owned());
        }
        if self
            .equipment_drops
            .iter()
            .any(|effect| effect.enchanted.is_none())
        {
            return Err("`equipment_drops` needs `enchanted`".to_owned());
        }
        let is_attribute = |effect: &EnchantmentEntityEffect| effect.has_attribute();
        let untargeted = [
            self.projectile_spawned,
            self.post_piercing_attack,
            self.hit_block,
            self.tick,
        ];
        if untargeted
            .iter()
            .copied()
            .flatten()
            .any(|effect| is_attribute(&effect.effect))
            || self
                .post_attack
                .iter()
                .any(|effect| is_attribute(&effect.effect))
        {
            return Err("`attribute` only works in `location_changed`".to_owned());
        }
        Ok(())
    }
}

impl EnchantmentEntityEffect {
    fn has_attribute(&self) -> bool {
        match self {
            Self::Attribute { .. } => true,
            Self::AllOf { effects } => effects.iter().any(Self::has_attribute),
            _ => false,
        }
    }
}

/// `value` with a `type` that has no `minecraft:`, as the types here name theirs.
fn with_short_type(mut value: Value) -> Value {
    if let Some(Value::String(kind)) = value.get_mut("type")
        && let Some(short) = kind.strip_prefix("minecraft:")
    {
        *kind = short.to_owned();
    }
    value
}

impl<'de> Deserialize<'de> for LevelBasedValue {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        if let Some(constant) = value.as_f64() {
            return Ok(Self::Constant(constant as f32));
        }
        let value = Self::deserialize(with_short_type(value)).map_err(D::Error::custom)?;
        if let Self::Clamped { min, max, .. } = value
            && max <= min
        {
            return Err(D::Error::custom("`max` must be larger than `min`"));
        }
        Ok(value)
    }
}

macro_rules! deserialize_by_type {
    ($($type:ty),*) => {$(
        impl<'de> Deserialize<'de> for $type {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let value = Value::deserialize(deserializer)?;
                Self::deserialize(with_short_type(value)).map_err(D::Error::custom)
            }
        }
    )*};
}

deserialize_by_type!(
    EffectBlockPredicate,
    EnchantmentEntityEffect,
    EnchantmentValueEffect
);

impl<'de> Deserialize<'de> for PositionSource {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let source = Self::deserialize(deserializer)?;
        if source.scale <= 0.0 {
            return Err(D::Error::custom("`scale` must be positive"));
        }
        if source.source_type == PositionSourceType::EntityPosition && source.scale != 1.0 {
            return Err(D::Error::custom("`entity_position` cannot have a `scale`"));
        }
        Ok(source)
    }
}

pub(super) fn leak<'de, D: Deserializer<'de>, T: DeserializeOwned>(
    deserializer: D,
) -> Result<&'static T, D::Error> {
    T::deserialize(deserializer).map(|value| &*Box::leak(Box::new(value)))
}

pub(super) fn leak_list<'de, D: Deserializer<'de>, T: DeserializeOwned>(
    deserializer: D,
) -> Result<&'static [T], D::Error> {
    Vec::deserialize(deserializer).map(|list| &*list.leak())
}

pub(super) fn identifier<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<&'static str, D::Error> {
    leaked_identifier(String::deserialize(deserializer)?)
}

fn leaked_identifier<E: Error>(name: String) -> Result<&'static str, E> {
    match Identifier::parse(&name) {
        Ok(_) => Ok(name.leak()),
        Err(_) => Err(E::custom(format!("{name:?} is not a valid name"))),
    }
}

pub(super) fn range<'de, const MIN: i32, const MAX: i32, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<i32, D::Error> {
    let value = i32::deserialize(deserializer)?;
    if (MIN..=MAX).contains(&value) {
        Ok(value)
    } else {
        Err(D::Error::custom(format!(
            "{value} is not between {MIN} and {MAX}"
        )))
    }
}

pub(super) fn present<'de, D: Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    serde_json::Map::deserialize(deserializer).map(|_| true)
}

pub(super) const fn zero() -> FloatProvider {
    FloatProvider::Constant(0.0)
}

pub(super) const fn one() -> f32 {
    1.0
}

fn float_between<'de, D: Deserializer<'de>>(
    deserializer: D,
    max: f32,
) -> Result<FloatProvider, D::Error> {
    const MIN: f32 = 1.0e-5;

    let provider = FloatProvider::deserialize(deserializer)?;
    if provider.get_min() < MIN || provider.get_max() > max {
        return Err(D::Error::custom(format!("not between {MIN} and {max}")));
    }
    Ok(provider)
}

pub(super) fn volume<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<FloatProvider, D::Error> {
    float_between(deserializer, 10.0)
}

pub(super) fn pitch<'de, D: Deserializer<'de>>(deserializer: D) -> Result<FloatProvider, D::Error> {
    float_between(deserializer, 2.0)
}

pub(super) fn requirements<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<LootCondition>, D::Error> {
    let requirements = Value::deserialize(deserializer)?;
    let condition = parse_condition(&requirements)
        .ok_or_else(|| D::Error::custom(format!("unsupported requirement {requirements}")))?;
    Ok(Some(condition.leak()))
}

pub(super) fn description<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<EnchantmentDescription, D::Error> {
    leak::<D, TextComponent>(deserializer).map(EnchantmentDescription::Text)
}

pub(super) fn effects<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<EnchantmentEffects, D::Error> {
    let mut effects: serde_json::Map<_, _> = serde_json::Map::deserialize(deserializer)?
        .into_iter()
        .map(|(name, effect)| match name.strip_prefix("minecraft:") {
            Some(short) => (short.to_owned(), effect),
            None => (name, effect),
        })
        .collect();

    // TODO: play these sounds instead of those of Quick Charge and Riptide.
    let mut sounds: Vec<SoundName> = Vec::new();
    if let Some(per_level) = effects.remove("trident_sound") {
        sounds = serde_json::from_value(per_level).map_err(D::Error::custom)?;
    }
    if let Some(per_level) = effects.remove("crossbow_charging_sounds") {
        let per_level: Vec<ChargingSounds> =
            serde_json::from_value(per_level).map_err(D::Error::custom)?;
        sounds.extend(
            per_level
                .into_iter()
                .flat_map(|level| [level.start, level.mid, level.end])
                .flatten(),
        );
    }
    for sound in sounds {
        sound.checked::<D::Error>()?;
    }
    EnchantmentEffects::deserialize(Value::Object(effects)).map_err(D::Error::custom)
}

/// Looks up what a definition names.
fn named<'de, D: Deserializer<'de>, T>(
    deserializer: D,
    kind: &str,
    find: impl FnOnce(&str) -> Option<T>,
) -> Result<T, D::Error> {
    let name = String::deserialize(deserializer)?;
    find(short(&name)).ok_or_else(|| unknown(kind, &name))
}

fn short(name: &str) -> &str {
    name.strip_prefix("minecraft:").unwrap_or(name)
}

fn unknown<E: Error>(kind: &str, name: &str) -> E {
    E::custom(format!("unknown {kind} {name:?}"))
}

pub(super) fn attribute<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<&'static Attributes, D::Error> {
    named(deserializer, "attribute", |name| {
        Attributes::ALL
            .iter()
            .find(|attribute| short(attribute.name) == name)
    })
}

pub(super) fn operation<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Operation, D::Error> {
    named(deserializer, "operation", Operation::from_name)
}

pub(super) fn damage_type<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<&'static DamageType>, D::Error> {
    named(deserializer, "damage type", crate::damage_types::from_name).map(Some)
}

pub(super) fn game_event<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<GameEvent>, D::Error> {
    named(deserializer, "game event", GameEvent::from_name).map(Some)
}

pub(super) fn block_interaction<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<&'static str, D::Error> {
    named(deserializer, "block interaction", |name| {
        ["none", "block", "mob", "tnt", "trigger"]
            .into_iter()
            .find(|interaction| *interaction == name)
    })
}

/// Vanilla `SoundEvent.CODEC`: a name, or a sound of a resource pack with its range.
#[derive(Deserialize)]
#[serde(untagged)]
enum SoundName {
    Registered(String),
    Direct {
        sound_id: String,
        #[serde(rename = "range")]
        _range: Option<f32>,
    },
}

impl SoundName {
    fn checked<E: Error>(self) -> Result<&'static str, E> {
        match self {
            Self::Registered(name) if Sound::from_name(short(&name)).is_none() => {
                Err(unknown("sound", &name))
            }
            Self::Registered(name) | Self::Direct { sound_id: name, .. } => leaked_identifier(name),
        }
    }
}

/// Vanilla `CrossbowItem.ChargingSounds`.
#[derive(Deserialize)]
struct ChargingSounds {
    start: Option<SoundName>,
    mid: Option<SoundName>,
    end: Option<SoundName>,
}

pub(super) fn sound<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Sound>, D::Error> {
    // TODO: explode with the sounds of resource packs.
    let (SoundName::Registered(name) | SoundName::Direct { sound_id: name, .. }) =
        SoundName::deserialize(deserializer)?;
    Sound::from_name(short(&name))
        .map(Some)
        .ok_or_else(|| unknown("sound", &name))
}

pub(super) fn sound_names<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<&'static [&'static str], D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Names {
        One(SoundName),
        PerLevel(Vec<SoundName>),
    }

    let names = match Names::deserialize(deserializer)? {
        Names::One(name) => vec![name],
        Names::PerLevel(names) => names,
    };
    let names: Vec<_> = names
        .into_iter()
        .map(SoundName::checked)
        .collect::<Result<_, _>>()?;
    Ok(names.leak())
}

pub(super) fn particle<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Particle, D::Error> {
    #[derive(Deserialize)]
    struct Options {
        #[serde(rename = "type")]
        kind: String,
        #[serde(flatten)]
        options: serde_json::Map<String, Value>,
    }

    let particle = Options::deserialize(deserializer)?;
    // TODO: send the options along with the particle.
    if !particle.options.is_empty() {
        return Err(D::Error::custom(format!(
            "particle {:?} has options, which are not supported yet",
            particle.kind
        )));
    }
    Particle::from_name(short(&particle.kind)).ok_or_else(|| unknown("particle", &particle.kind))
}

pub(super) fn some_particle<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Particle>, D::Error> {
    particle(deserializer).map(Some)
}

/// Vanilla `RegistryCodecs.holderSet`: a tag, a name or a list of names.
fn holder_set(
    registry: RegistryKey,
    id_of: impl Fn(&str) -> Option<u16>,
    set: &Value,
) -> Result<HolderSet, String> {
    match set.as_str().and_then(|name| name.strip_prefix('#')) {
        Some(tag) => Ok(HolderSet::tag(registry, tag)),
        None => direct_set(id_of, set),
    }
}

fn direct_set(id_of: impl Fn(&str) -> Option<u16>, set: &Value) -> Result<HolderSet, String> {
    let names = match set {
        Value::Array(names) => names.as_slice(),
        name => std::slice::from_ref(name),
    };
    let ids: Vec<u16> = names
        .iter()
        .map(|name| {
            name.as_str()
                .and_then(&id_of)
                .ok_or_else(|| format!("unknown entry {name}"))
        })
        .collect::<Result<_, _>>()?;
    Ok(HolderSet::Direct(ids.leak()))
}

macro_rules! holder_sets {
    ($($name:ident: $key:ident, $id_of:expr;)*) => {$(
        pub(super) fn $name<'de, D: Deserializer<'de>>(
            deserializer: D,
        ) -> Result<HolderSet, D::Error> {
            let set = Value::deserialize(deserializer)?;
            holder_set(RegistryKey::$key, $id_of, &set).map_err(D::Error::custom)
        }
    )*};
}

fn id_of<T: IDSetContent + 'static>(name: &str) -> Option<u16> {
    T::from_str(name).map(T::registry_id)
}

holder_sets! {
    items: Item, |name| Item::from_registry_key(name).map(|item| item.id);
    blocks: Block, id_of::<Block>;
    entity_types: EntityType, id_of::<EntityType>;
    fluids: Fluid, |name| Fluid::from_registry_key(short(name)).map(|fluid| fluid.id);
}

/// Vanilla has no tags of these.
pub(super) fn status_effects<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<HolderSet, D::Error> {
    let set = Value::deserialize(deserializer)?;
    let id_of = |name: &str| StatusEffect::from_name(short(name)).map(StatusEffect::registry_id);
    direct_set(id_of, &set).map_err(D::Error::custom)
}

pub(super) fn some_items<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<HolderSet>, D::Error> {
    items(deserializer).map(Some)
}

pub(super) fn immune_blocks<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<HolderSet>, D::Error> {
    blocks(deserializer).map(Some)
}

pub(super) fn block_tag<'de, D: Deserializer<'de>>(deserializer: D) -> Result<HolderSet, D::Error> {
    let tag = String::deserialize(deserializer)?;
    Ok(HolderSet::tag(RegistryKey::Block, &tag))
}

pub(super) fn source_only<'de, D: Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    let state = serde_json::Map::deserialize(deserializer)?;
    match (state.len(), state.get("source").and_then(Value::as_str)) {
        (0, _) => Ok(false),
        (1, Some("true")) => Ok(true),
        _ => Err(D::Error::custom(
            "only `source` = `true` is supported for fluids",
        )),
    }
}

type Properties = std::collections::BTreeMap<String, String>;

pub(super) fn properties<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<&'static [(&'static str, &'static str)], D::Error> {
    let properties: Vec<_> = Properties::deserialize(deserializer)?
        .into_iter()
        .map(|(name, value)| (&*name.leak(), &*value.leak()))
        .collect();
    Ok(properties.leak())
}

/// Vanilla `BlockStateProvider.CODEC`, of which only a fixed state is supported.
pub(super) fn block_state<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<&'static BlockState, D::Error> {
    #[derive(Deserialize)]
    struct Fixed {
        id: String,
        #[serde(default)]
        properties: Properties,
    }

    let provider = with_short_type(Value::deserialize(deserializer)?);
    let state = match provider.get("type").and_then(Value::as_str) {
        None => &provider,
        Some("simple") => provider.get("state").unwrap_or(&Value::Null),
        Some(kind) => {
            return Err(D::Error::custom(format!(
                "block state provider {kind:?} is not supported yet"
            )));
        }
    };
    let state = Fixed::deserialize(state).map_err(D::Error::custom)?;
    let block = Block::from_name(&state.id).ok_or_else(|| unknown("block", &state.id))?;
    let mut id = block.default_state.id;
    for (name, value) in &state.properties {
        id = block
            .parse_property(name, value)
            .ok()
            .and_then(|property| block.with_property(id, property))
            .ok_or_else(|| {
                D::Error::custom(format!("{} has no state {name} = {value}", state.id))
            })?;
    }
    Ok(BlockState::from_id(id))
}

#[cfg(test)]
mod tests {
    use puffkin_util::random::RandomSource;
    use serde_json::json;

    use super::*;
    use crate::data_component_impl::EnchantmentsImpl;

    fn definition(effects: Value) -> Value {
        json!({
            "description": {"text": "Life Steal", "color": "gold"},
            "supported_items": "#minecraft:enchantable/sharp_weapon",
            "exclusive_set": ["minecraft:sharpness", "test:other"],
            "weight": 2,
            "max_level": 3,
            "min_cost": {"base": 10, "per_level_above_first": 5},
            "max_cost": {"base": 40, "per_level_above_first": 5},
            "anvil_cost": 4,
            "slots": ["mainhand"],
            "effects": effects
        })
    }

    fn parse(definition: &Value) -> Result<Enchantment, String> {
        Enchantment::parse(43, "test:lifesteal", definition, |name| match name {
            "test:other" => Some(44),
            name => Enchantment::from_name(name).map(|enchantment| enchantment.id.into()),
        })
    }

    /// Every vanilla definition reads as what the generator made of it.
    #[test]
    fn vanilla_definitions_read_like_the_generated_ones() {
        let folder = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../assets/datapack/data/minecraft/enchantment"
        );
        for built_in in Enchantment::BUILT_IN {
            let file = format!("{folder}/{}.json", built_in.registry_key);
            let json = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
            let read = Enchantment::parse(built_in.id, built_in.name, &json, |_| None).unwrap();
            let text = |enchantment: &Enchantment| {
                // `LazyLock` prints as uninit until its value is needed.
                format!(
                    "{:#?}",
                    (
                        &enchantment.registry_key,
                        enchantment.get_fullname(2),
                        enchantment.supported_items,
                        enchantment.primary_items,
                        enchantment.exclusive_set,
                        (
                            enchantment.max_level,
                            enchantment.weight,
                            enchantment.anvil_cost
                        ),
                        (enchantment.min_cost, enchantment.max_cost),
                        &enchantment.slots,
                        &enchantment.effects,
                    )
                )
            };
            assert_eq!(text(&read), text(built_in), "{}", built_in.name);
        }
    }

    #[test]
    fn a_custom_item_is_not_its_base() {
        let base = &Item::DIAMOND_PICKAXE;
        let pickaxe = crate::custom_item::add("parse:pickaxe", base, Vec::new(), None).unwrap();
        let mut definition = definition(json!({}));
        definition["supported_items"] = json!(["parse:pickaxe"]);
        let enchantment = parse(&definition).unwrap();
        assert!(enchantment.can_enchant(pickaxe));
        assert!(!enchantment.can_enchant(base));
    }

    #[test]
    fn a_definition_becomes_an_enchantment() {
        let enchantment = parse(&definition(json!({
            "damage": [{"effect": {"type": "add", "value": {
                "type": "minecraft:linear", "base": 1.0, "per_level_above_first": 0.5
            }}}],
            "minecraft:post_attack": [{
                "enchanted": "attacker",
                "affected": "attacker",
                "effect": {
                    "type": "minecraft:apply_mob_effect",
                    "to_apply": "minecraft:regeneration",
                    "min_duration": 1, "max_duration": 1,
                    "min_amplifier": 0, "max_amplifier": 0
                },
                "requirements": {
                    "type": "minecraft:random_chance", "chance": 0.5
                }
            }],
            "minecraft:trident_sound": []
        })))
        .unwrap();

        assert_eq!(enchantment.name, "test:lifesteal");
        assert_eq!(enchantment.registry_key, "test:lifesteal");
        assert!(enchantment.can_enchant(&Item::DIAMOND_SWORD));
        assert!(!enchantment.can_enchant(&Item::STICK));
        assert!(!enchantment.are_compatible(&Enchantment::SHARPNESS));
        assert!(enchantment.are_compatible(&Enchantment::UNBREAKING));
        assert!(enchantment.is_enchantment_compatible(&EnchantmentsImpl::default()));
        assert_eq!(
            serde_json::to_value(enchantment.get_fullname(2)).unwrap()["color"],
            "gold"
        );
        let [damage] = enchantment.effects.damage else {
            panic!("no damage effect");
        };
        let random = RandomSource::default();
        assert!((damage.effect.process(3, 4.0, &random) - 6.0).abs() < 1.0e-6);
        let [post_attack] = enchantment.effects.post_attack else {
            panic!("no attack effect");
        };
        assert!(post_attack.requirements.is_some());
    }

    /// Clients read the definition too and leave when they cannot.
    #[test]
    fn what_vanilla_refuses_is_an_error() {
        let effect = |effect| json!({"tick": [{"effect": effect}]});
        for (effects, expected) in [
            (json!({"on_hit": []}), "unknown field `on_hit`"),
            (effect(json!({"type": "fly"})), "unknown variant `fly`"),
            (
                effect(json!({"type": "ignite"})),
                "missing field `duration`",
            ),
            (
                effect(
                    json!({"type": "damage_entity", "min_damage": 1, "max_damage": 1,
                    "damage_type": "test:missing"}),
                ),
                "unknown damage type",
            ),
            (
                effect(json!({"type": "ignite", "duration": {
                    "type": "clamped", "value": 1, "min": 2, "max": 1}})),
                "`max` must be larger",
            ),
            (
                effect(json!({"type": "attribute", "id": "test:speed",
                    "attribute": "movement_speed", "amount": 1, "operation": "add_value"})),
                "`attribute` only works in",
            ),
            (
                effect(json!({"type": "run_function", "function": "My Function"})),
                "is not a valid name",
            ),
            (
                effect(
                    json!({"type": "play_sound", "sound": "test:ding", "volume": 1, "pitch": 1}),
                ),
                "unknown sound",
            ),
            (
                json!({"post_attack": [{"effect": {"type": "ignite", "duration": 1}}]}),
                "needs `enchanted` and `affected`",
            ),
            (
                json!({"prevent_armor_change": [1]}),
                "invalid type: sequence",
            ),
            (json!({"trident_sound": ["test:ding"]}), "unknown sound"),
            (
                json!({"crossbow_charging_sounds": [{"mid": {"sound_id": "My Sound"}}]}),
                "is not a valid name",
            ),
        ] {
            let error = parse(&definition(effects)).unwrap_err();
            assert!(error.contains(expected), "{error}");
        }

        let mut too_high = definition(json!({}));
        too_high["max_level"] = json!(256);
        assert!(parse(&too_high).unwrap_err().contains("between 1 and 255"));
        let mut unknown_item = definition(json!({}));
        unknown_item["supported_items"] = json!(["minecraft:not_an_item"]);
        assert!(parse(&unknown_item).unwrap_err().contains("not_an_item"));
    }
}
