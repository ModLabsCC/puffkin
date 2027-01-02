//! The `entity` folders of data packs, see [`puffkin_data::custom_mob`].

use std::path::Path;

use puffkin_data::attributes::Attributes;
use puffkin_data::custom_mob::{self, Definition, Sounds, Spawn};
use puffkin_data::entity::EntityType;
use puffkin_util::identifier::Identifier;
use serde_json::{Map, Value};
use tracing::error;

use super::block_loader::{field, only_has};
use super::item_loader::{Definitions, check_name};

/// What a mob can have besides its base.
const FIELDS: [&str; 5] = ["base", "attributes", "experience", "sounds", "spawns"];
const SOUND_FIELDS: [&str; 3] = ["ambient", "hurt", "death"];
const SPAWN_FIELDS: [&str; 3] = ["biomes", "weight", "count"];
const COUNT_FIELDS: [&str; 2] = ["min", "max"];
/// The most mobs in a group, and the highest weight.
const MAX_SPAWN_NUMBER: i32 = 1 << 16;

/// Adds the mobs. Leaves out broken ones.
pub fn add_mobs(definitions: Definitions) {
    for (name, (path, definition)) in definitions.0 {
        if let Err(e) = add(&name, &definition, &path) {
            error!("Couldn't load mob {name} from {}: {e}", path.display());
        }
    }
}

fn add(name: &str, json: &Value, _file: &Path) -> Result<&'static EntityType, String> {
    check_name(name)?;
    custom_mob::add(name, parse(json)?)
}

fn parse(definition: &Value) -> Result<Definition, String> {
    let fields = definition.as_object().ok_or("it has to be an object")?;
    only_has(fields, &FIELDS)?;
    let base = fields.get("base").and_then(Value::as_str);
    let base = base.ok_or("it needs a base, the mob of the game that it works like")?;
    let base = EntityType::from_name(base)
        .filter(|entity| entity.can_be_base())
        .ok_or_else(|| format!("its base can't be {base}"))?;
    let none = Map::new();
    let attributes = field(fields, "attributes", "an object", Value::as_object)?.unwrap_or(&none);
    let attributes = attributes
        .iter()
        .map(|(name, value)| attribute(base, name, value));
    let sounds = field(fields, "sounds", "an object", Value::as_object)?.unwrap_or(&none);
    only_has(sounds, &SOUND_FIELDS)?;
    let sound = |name| field(sounds, name, "the name of a sound", identifier);
    let spawns = field(fields, "spawns", "a list", Value::as_array)?;
    let spawns = spawns.into_iter().flatten().map(spawn);
    Ok(Definition {
        base,
        attributes: attributes.collect::<Result<_, _>>()?,
        experience: field(fields, "experience", "a whole number from 0", |value| {
            u32::try_from(value.as_u64()?).ok()
        })?,
        sounds: Sounds {
            ambient: sound("ambient")?,
            hurt: sound("hurt")?,
            death: sound("death")?,
        },
        spawns: spawns.collect::<Result<_, _>>()?,
    })
}

/// The full name that a field has.
fn identifier(value: &Value) -> Option<Box<str>> {
    let name = Identifier::parse(value.as_str()?).ok()?;
    Some(name.to_string().into())
}

fn attribute(base: &EntityType, name: &str, value: &Value) -> Result<(Attributes, f64), String> {
    let has_name = |attribute: &Attributes| {
        attribute.name.strip_prefix("minecraft:") == Some(name) || attribute.name == name
    };
    let known = base.attributes.iter().map(|(attribute, _)| attribute);
    let attribute = known.clone().find(|attribute| has_name(attribute));
    let attribute = attribute.ok_or_else(|| {
        let known: Vec<_> = known
            .map(|known| known.name.strip_prefix("minecraft:").unwrap_or(known.name))
            .collect();
        format!(
            "{} has no {name}, only {}",
            base.resource_name,
            known.join(", ")
        )
    })?;
    let (min, max) = (attribute.min_value, attribute.max_value);
    let value = value
        .as_f64()
        .filter(|value| (min..=max).contains(value))
        .ok_or_else(|| format!("{name} has to be from {min} to {max}, not {value}"))?;
    Ok((attribute.clone(), value))
}

fn spawn(value: &Value) -> Result<Spawn, String> {
    let fields = value
        .as_object()
        .ok_or("each of spawns has to be an object")?;
    only_has(fields, &SPAWN_FIELDS)?;
    let biomes = field(fields, "biomes", "the names of biomes or tags", |value| {
        let names = match value {
            Value::Array(names) => names.iter().map(biome).collect::<Option<Vec<_>>>()?,
            name => vec![biome(name)?],
        };
        (!names.is_empty()).then_some(names)
    })?;
    let weight = field(fields, "weight", "a whole number from 1", positive)?;
    let count = field(
        fields,
        "count",
        "a number, or an object with min and max",
        |count| match count {
            Value::Object(count) => {
                only_has(count, &COUNT_FIELDS).ok()?;
                let (min, max) = (positive(count.get("min")?)?, positive(count.get("max")?)?);
                (min <= max).then_some((min, max))
            }
            count => positive(count).map(|count| (count, count)),
        },
    )?;
    let (min_count, max_count) = count.unwrap_or((1, 1));
    Ok(Spawn {
        biomes: biomes.ok_or("each of spawns needs biomes")?,
        weight: weight.ok_or("each of spawns needs a weight, such as 100 for zombies")?,
        min_count,
        max_count,
    })
}

fn biome(name: &Value) -> Option<Box<str>> {
    let Some(tag) = name.as_str()?.strip_prefix('#') else {
        return identifier(name);
    };
    let tag = Identifier::parse(tag).ok()?;
    Some(format!("#{tag}").into())
}

fn positive(value: &Value) -> Option<i32> {
    let number = i32::try_from(value.as_i64()?).ok()?;
    (1..=MAX_SPAWN_NUMBER).contains(&number).then_some(number)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_mob_has_what_its_pack_says() {
        let golem = parse(&json!({
            "base": "minecraft:iron_golem",
            "attributes": {"max_health": 250, "minecraft:scale": 1.5},
            "experience": 20,
            "sounds": {"hurt": "demo:golem.hurt", "death": "entity.iron_golem.death"},
            "spawns": [
                {"biomes": "desert", "weight": 5},
                {
                    "biomes": ["#is_forest", "demo:cave"],
                    "weight": 10,
                    "count": {"min": 2, "max": 4},
                },
            ],
        }));
        let spawn = |biomes: &[&str], weight, min_count, max_count| Spawn {
            biomes: biomes.iter().map(|name| (*name).into()).collect(),
            weight,
            min_count,
            max_count,
        };
        let expected = Definition {
            base: &EntityType::IRON_GOLEM,
            attributes: vec![(Attributes::MAX_HEALTH, 250.0), (Attributes::SCALE, 1.5)],
            experience: Some(20),
            sounds: Sounds {
                ambient: None,
                hurt: Some("demo:golem.hurt".into()),
                death: Some("minecraft:entity.iron_golem.death".into()),
            },
            spawns: vec![
                spawn(&["minecraft:desert"], 5, 1, 1),
                spawn(&["#minecraft:is_forest", "demo:cave"], 10, 2, 4),
            ],
        };
        assert_eq!(golem, Ok(expected));
        let plain = parse(&json!({"base": "zombie"}));
        assert_eq!(plain, Ok(Definition::of(&EntityType::ZOMBIE)));
    }

    #[test]
    fn tells_what_is_wrong_with_a_mob() {
        let error = |fields: Value| {
            let mut definition = json!({"base": "cow"});
            let fields = fields.as_object().unwrap().clone();
            definition.as_object_mut().unwrap().extend(fields);
            parse(&definition).unwrap_err()
        };
        for base in ["player", "item", "ender_dragon", "demo:missing"] {
            assert!(
                error(json!({ "base": base })).contains("base can't be"),
                "{base}"
            );
        }
        assert!(error(json!({"health": 5})).contains("no field health"));
        let attribute = |name: &str, value: Value| error(json!({"attributes": {name: value}}));
        assert!(attribute("attack_damage", json!(5)).contains("cow has no attack_damage, only"));
        assert!(attribute("max_health", json!(0)).contains("max_health has to be from 1 to 1024"));
        assert!(attribute("max_health", json!("5")).contains("max_health has to be"));
        assert!(error(json!({"sounds": {"angry": "a"}})).contains("no field angry"));
        assert!(error(json!({"sounds": {"hurt": "A b"}})).contains("the name of a sound"));
        let spawn = |spawn: Value| error(json!({ "spawns": [spawn] }));
        assert!(spawn(json!({"weight": 1})).contains("needs biomes"));
        assert!(spawn(json!({"biomes": "desert"})).contains("needs a weight"));
        assert!(spawn(json!({"biomes": [], "weight": 1})).contains("the names of biomes"));
        let count = |count: Value| spawn(json!({"biomes": "desert", "weight": 1, "count": count}));
        assert!(count(json!(0)).contains("a number, or"));
        assert!(count(json!({"min": 3, "max": 2})).contains("a number, or"));
    }
}
