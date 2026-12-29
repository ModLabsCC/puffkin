//! The `dimension_type`s of data packs, read like vanilla's `DimensionType.DIRECT_CODEC`.

use std::collections::HashMap;

use puffkin_data::dimension::{BedRule, BedRuleOption, Dimension, Infiniburn, Skybox};
use puffkin_data::registry::RegistryEntryData;
use puffkin_data::{Block, BlockId};
use puffkin_nbt::Nbt;
use puffkin_nbt::deserializer::{NbtReadHelperJava, NbtStreamReader};
use puffkin_util::math::int_provider::IntProvider;
use serde::Deserialize;
use serde::de::{Deserializer, Error};
use serde_json::{Map, Value};
use tracing::error;

pub(super) const REGISTRY: &str = "minecraft:dimension_type";

/// `DimensionType.Y_SIZE`, the most blocks a dimension can be high.
const Y_SIZE: i32 = (1 << 12) - 32;
/// `DimensionType.MAX_Y`.
const MAX_Y: i32 = (Y_SIZE >> 1) - 1;
/// `DimensionType.MIN_Y`.
const MIN_Y: i32 = MAX_Y - Y_SIZE + 1;
/// `DimensionType.MIN_HEIGHT`.
const MIN_HEIGHT: i32 = 16;

type BoolField = fn(&mut Dimension) -> &mut bool;
type FloatField = fn(&mut Dimension) -> &mut Option<f32>;
type ColorField = fn(&mut Dimension) -> &mut Option<i32>;

/// Boolean `EnvironmentAttributes` of a dimension type: key, vanilla default, field.
const BOOL_ATTRIBUTES: [(&str, bool, BoolField); 7] = [
    ("gameplay/fast_lava", false, |d| &mut d.fast_lava),
    ("gameplay/water_evaporates", false, |d| {
        &mut d.water_evaporates
    }),
    ("gameplay/respawn_anchor_works", false, |d| {
        &mut d.respawn_anchor_works
    }),
    ("gameplay/piglins_zombify", true, |d| &mut d.piglins_zombify),
    ("gameplay/snow_golem_melts", false, |d| {
        &mut d.snow_golem_melts
    }),
    ("gameplay/can_start_raid", true, |d| &mut d.can_start_raid),
    ("gameplay/nether_portal_spawns_piglin", false, |d| {
        &mut d.nether_portal_spawns_piglin
    }),
];

const FLOAT_ATTRIBUTES: [(&str, FloatField); 5] = [
    ("visual/sky_light_factor", |d| &mut d.sky_light_factor),
    ("visual/fog_start_distance", |d| &mut d.fog_start_distance),
    ("visual/fog_end_distance", |d| &mut d.fog_end_distance),
    ("visual/cloud_height", |d| &mut d.cloud_height),
    ("gameplay/sky_light_level", |d| &mut d.sky_light_level),
];

const COLOR_ATTRIBUTES: [(&str, ColorField); 5] = [
    ("visual/sky_color", |d| &mut d.sky_color),
    ("visual/fog_color", |d| &mut d.fog_color),
    ("visual/cloud_color", |d| &mut d.cloud_color),
    ("visual/ambient_light_color", |d| &mut d.ambient_light_color),
    ("visual/sky_light_color", |d| &mut d.sky_light_color),
];

// TODO: gameplay/straw_bed_rule (destroy_on_leave), straw beds use bed_rule
const BED_RULE: &str = "gameplay/bed_rule";

#[derive(Deserialize)]
struct Definition {
    #[serde(default)]
    has_fixed_time: bool,
    has_skylight: bool,
    has_ceiling: bool,
    has_ender_dragon_fight: bool,
    coordinate_scale: f64,
    min_y: i32,
    height: i32,
    logical_height: i32,
    infiniburn: Value,
    ambient_light: f32,
    monster_spawn_light_level: IntProvider,
    monster_spawn_block_light_limit: u8,
    #[serde(default)]
    attributes: Map<String, Value>,
    #[serde(default)]
    timelines: Value,
    default_clock: Option<String>,
    #[serde(default, deserialize_with = "skybox")]
    skybox: Option<Skybox>,
}

fn skybox<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Skybox>, D::Error> {
    match String::deserialize(deserializer)?.as_str() {
        "none" => Ok(Some(Skybox::None)),
        "overworld" => Ok(Some(Skybox::Overworld)),
        "end" => Ok(Some(Skybox::End)),
        name => Err(D::Error::custom(format!("unknown skybox {name}"))),
    }
}

/// Reads the types in `definitions`. Clients can't read an invalid one, so it is logged and taken
/// out of the `entries` they get.
// TODO: vanilla refuses to start when a data pack fails to load.
pub(super) fn read_all<S: std::hash::BuildHasher>(
    definitions: HashMap<String, Value>,
    entries: &mut HashMap<String, RegistryEntryData, S>,
) -> Vec<Dimension> {
    let mut types = Vec::with_capacity(definitions.len());
    for (name, definition) in definitions {
        match read(&name, definition) {
            Ok(dimension_type) => types.push(dimension_type),
            Err(reason) => {
                error!("Invalid dimension_type {name}: {reason}");
                entries.remove(&name);
            }
        }
    }
    types
}

/// Reads the type `name`. The registry gives it its id.
fn read(name: &str, definition: Value) -> Result<Dimension, String> {
    let definition: Definition =
        serde_json::from_value(definition).map_err(|error| error.to_string())?;
    check(&definition)?;

    let infiniburn = infiniburn(&definition.infiniburn)?;
    let timelines = definition.timelines.as_str();
    let name = Dimension::from_name(name).map_or_else(|| leak(name), |known| known.minecraft_name);
    let mut dimension = Dimension {
        type_id: 0,
        type_name: name,
        minecraft_name: name,
        fixed_time: None,
        has_fixed_time: definition.has_fixed_time,
        has_skylight: definition.has_skylight,
        has_ceiling: definition.has_ceiling,
        has_ender_dragon_fight: definition.has_ender_dragon_fight,
        coordinate_scale: definition.coordinate_scale,
        min_y: definition.min_y,
        height: definition.height,
        logical_height: definition.logical_height,
        infiniburn,
        ambient_light: definition.ambient_light,
        monster_spawn_light_level: definition.monster_spawn_light_level,
        monster_spawn_block_light_limit: definition.monster_spawn_block_light_limit,
        timelines: timelines.map(leak),
        default_clock: definition
            .default_clock
            .map(|clock| leak(&namespaced(&clock))),
        skybox: definition.skybox.unwrap_or(Skybox::Overworld),
        ..Dimension::OVERWORLD
    };
    read_attributes(&mut dimension, &definition.attributes)
        .map_err(|key| format!("invalid attribute {key}"))?;
    Ok(dimension)
}

/// The entry of a type for clients, with another height.
pub(super) fn with_height(
    entry: &[u8],
    min_y: i32,
    height: i32,
    logical_height: i32,
) -> Option<Box<[u8]>> {
    let mut reader = NbtReadHelperJava::new(NbtStreamReader(std::io::Cursor::new(entry)));
    let mut entry = Nbt::read_unnamed(&mut reader).ok()?;
    entry.root_tag.put_int("min_y", min_y);
    entry.root_tag.put_int("height", height);
    entry.root_tag.put_int("logical_height", logical_height);
    Some(Box::from(&*entry.write_unnamed()))
}

fn leak(name: &str) -> &'static str {
    Box::leak(name.into())
}

fn namespaced(name: &str) -> String {
    if name.contains(':') {
        name.to_owned()
    } else {
        format!("minecraft:{name}")
    }
}

/// The limits of the codec and those of the `DimensionType` constructor.
fn check(definition: &Definition) -> Result<(), String> {
    let in_range = |name, value: i32, min, max| {
        if (min..=max).contains(&value) {
            Ok(())
        } else {
            Err(format!("{name} is {value}, not in {min}..{max}"))
        }
    };
    in_range("min_y", definition.min_y, MIN_Y, MAX_Y)?;
    in_range("height", definition.height, MIN_HEIGHT, Y_SIZE)?;
    in_range("logical_height", definition.logical_height, 0, Y_SIZE)?;
    let block_light = i32::from(definition.monster_spawn_block_light_limit);
    in_range("monster_spawn_block_light_limit", block_light, 0, 15)?;
    let light = &definition.monster_spawn_light_level;
    in_range("monster_spawn_light_level", light.get_min(), 0, 15)?;
    in_range("monster_spawn_light_level", light.get_max(), 0, 15)?;
    if !(1.0e-5..=3.0e7).contains(&definition.coordinate_scale) {
        return Err("coordinate_scale is not in 0.00001..30000000".to_owned());
    }
    if definition.min_y + definition.height > MAX_Y + 1 {
        return Err(format!(
            "min_y + height cannot be higher than: {}",
            MAX_Y + 1
        ));
    }
    if definition.logical_height > definition.height {
        return Err("logical_height cannot be higher than height".to_owned());
    }
    if definition.height % 16 != 0 {
        return Err("height has to be multiple of 16".to_owned());
    }
    if definition.min_y % 16 != 0 {
        return Err("min_y has to be a multiple of 16".to_owned());
    }
    Ok(())
}

/// A tag with `#`, a block or a list of blocks.
fn infiniburn(value: &Value) -> Result<Infiniburn, String> {
    if let Some(tag) = value.as_str().and_then(|name| name.strip_prefix('#')) {
        return Ok(Infiniburn::Tag(leak(&namespaced(tag))));
    }
    let blocks = match value {
        Value::Array(blocks) => blocks.as_slice(),
        block => std::slice::from_ref(block),
    };
    let blocks: Option<Vec<BlockId>> = blocks
        .iter()
        .map(|name| Block::from_name(name.as_str()?).map(|block| block.id))
        .collect();
    let blocks = blocks.ok_or_else(|| format!("infiniburn {value} has an unknown block"))?;
    Ok(Infiniburn::Blocks(Vec::leak(blocks)))
}

fn read_attributes(
    dimension: &mut Dimension,
    attributes: &Map<String, Value>,
) -> Result<(), &'static str> {
    for (key, default, field) in BOOL_ATTRIBUTES {
        *field(dimension) = bool_attribute(attributes, key, default)?;
    }
    for (key, field) in FLOAT_ATTRIBUTES {
        let value = attribute(attributes, key).map(override_value);
        *field(dimension) = match value {
            Some(value) => Some(value.and_then(Value::as_f64).ok_or(key)? as f32),
            None => None,
        };
    }
    for (key, field) in COLOR_ATTRIBUTES {
        let value = attribute(attributes, key).map(override_value);
        *field(dimension) = match value {
            Some(value) => Some(value.and_then(color).ok_or(key)?),
            None => None,
        };
    }
    dimension.bed_rule = bed_rule(attributes)?;
    Ok(())
}

/// Attribute `key`, with or without the `minecraft:` namespace.
fn attribute<'a>(attributes: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    attributes
        .get(&format!("minecraft:{key}"))
        .or_else(|| attributes.get(key))
}

/// The value of an attribute that only overrides.
// TODO: the other modifiers of numbers and colors, which vanilla's own types don't use.
fn override_value(value: &Value) -> Option<&Value> {
    match value.get("modifier").and_then(Value::as_str) {
        None => Some(value),
        Some("override") => value.get("argument"),
        Some(_) => None,
    }
}

/// `#rrggbb`, `#aarrggbb` or a number.
fn color(value: &Value) -> Option<i32> {
    match value {
        Value::String(color) => {
            let digits = color.strip_prefix('#')?;
            u32::from_str_radix(digits, 16)
                .ok()
                .map(|color| color as i32)
        }
        _ => value.as_i64().map(|color| color as i32),
    }
}

/// `EnvironmentAttributeMap.Entry` of a boolean attribute applied to `default`.
fn bool_attribute(
    attributes: &Map<String, Value>,
    key: &'static str,
    default: bool,
) -> Result<bool, &'static str> {
    let Some(value) = attribute(attributes, key) else {
        return Ok(default);
    };
    if let Some(value) = value.as_bool() {
        return Ok(value);
    }
    let argument = value.get("argument").and_then(Value::as_bool).ok_or(key)?;
    match value.get("modifier").and_then(Value::as_str).ok_or(key)? {
        "override" => Ok(argument),
        "and" => Ok(argument && default),
        "nand" => Ok(!argument || !default),
        "or" => Ok(argument || default),
        "nor" => Ok(!argument && !default),
        "xor" => Ok(argument ^ default),
        "xnor" => Ok(argument == default),
        _ => Err(key),
    }
}

/// `BedRule.CODEC`, override only; default `CAN_SLEEP_WHEN_DARK`.
fn bed_rule(attributes: &Map<String, Value>) -> Result<BedRule, &'static str> {
    let Some(rule) = attribute(attributes, BED_RULE) else {
        return Ok(BedRule {
            can_sleep: BedRuleOption::WhenDark,
            can_set_spawn: BedRuleOption::Always,
            destroy_on_use: false,
        });
    };
    let rule = override_value(rule).ok_or(BED_RULE)?;
    let option = |name| match rule.get(name).and_then(Value::as_str) {
        Some("always") => Ok(BedRuleOption::Always),
        Some("when_dark") => Ok(BedRuleOption::WhenDark),
        Some("never") => Ok(BedRuleOption::Never),
        _ => Err(BED_RULE),
    };
    let destroy_on_use = rule.get("destroy_on_use").and_then(Value::as_bool);
    Ok(BedRule {
        can_sleep: option("can_sleep")?,
        can_set_spawn: option("can_set_spawn")?,
        destroy_on_use: destroy_on_use.unwrap_or(false),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn vanilla(name: &str) -> Value {
        let folder = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../assets/datapack/data/minecraft/dimension_type"
        );
        let file = std::fs::read_to_string(format!("{folder}/{name}.json")).unwrap();
        serde_json::from_str(&file).unwrap()
    }

    fn overworld_with(mut changes: Value) -> Value {
        let mut definition = vanilla("overworld");
        let changes = changes.as_object_mut().unwrap();
        definition.as_object_mut().unwrap().append(changes);
        definition
    }

    #[test]
    fn vanilla_types_read_as_they_are_built_in() {
        for built_in in Dimension::BUILT_IN {
            let name = built_in.minecraft_name;
            let definition = vanilla(name.strip_prefix("minecraft:").unwrap());
            let mut read = read(name, definition).unwrap();
            read.type_id = built_in.type_id;
            assert_eq!(format!("{read:?}"), format!("{built_in:?}"));
        }
    }

    #[test]
    fn a_type_brings_its_own_height_light_and_rules() {
        let definition = overworld_with(json!({
            "min_y": -512, "height": 1536, "logical_height": 1000,
            "ambient_light": 0.5, "infiniburn": ["minecraft:stone", "dirt"],
            "monster_spawn_light_level": {
                "type": "uniform", "min_inclusive": 2, "max_inclusive": 5
            },
            "attributes": {
                "gameplay/fast_lava": true,
                "minecraft:gameplay/can_start_raid": { "modifier": "nand", "argument": true }
            }
        }));
        let dimension = read("test:tall", definition).unwrap();
        assert_eq!(dimension.type_name, "test:tall");
        assert_eq!((dimension.min_y, dimension.height), (-512, 1536));
        assert_eq!(dimension.logical_height, 1000);
        assert_eq!(dimension.ambient_light, 0.5);
        assert_eq!(dimension.monster_spawn_light_level.get_max(), 5);
        let blocks = Infiniburn::Blocks(&[Block::STONE.id, Block::DIRT.id]);
        assert_eq!(dimension.infiniburn, blocks);
        assert!(dimension.fast_lava && !dimension.can_start_raid);
        assert_eq!(dimension.cloud_height, None, "the overworld has clouds");
    }

    #[test]
    fn heights_vanilla_refuses_are_refused() {
        for (changes, reason) in [
            (json!({ "height": 8 }), "height is 8, not in 16..4064"),
            (
                json!({ "min_y": -2048 }),
                "min_y is -2048, not in -2032..2031",
            ),
            (
                json!({ "min_y": 1024, "height": 1024 }),
                "min_y + height cannot be higher than: 2032",
            ),
            (
                json!({ "logical_height": 400 }),
                "logical_height cannot be higher than height",
            ),
            (json!({ "height": 392 }), "height has to be multiple of 16"),
            (json!({ "min_y": -60 }), "min_y has to be a multiple of 16"),
        ] {
            let error = read("test:broken", overworld_with(changes)).unwrap_err();
            assert_eq!(error, reason);
        }
    }

    #[test]
    fn clients_get_no_invalid_type() {
        let entry = |name: &str| {
            let entry_id = name.to_owned();
            (
                entry_id.clone(),
                RegistryEntryData {
                    entry_id,
                    data: None,
                },
            )
        };
        let mut entries = HashMap::from([entry("test:good"), entry("test:broken")]);
        let definitions = HashMap::from([
            ("test:good".to_owned(), vanilla("overworld")),
            ("test:broken".to_owned(), json!({ "min_y": 0 })),
        ]);
        let types = read_all(definitions, &mut entries);
        assert_eq!(types.len(), 1);
        assert_eq!(types[0].type_name, "test:good");
        assert!(entries.contains_key("test:good") && !entries.contains_key("test:broken"));
    }
}
