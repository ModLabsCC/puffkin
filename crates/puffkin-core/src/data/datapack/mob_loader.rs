//! The `entity` folders of data packs, see [`puffkin_data::custom_mob`].

use std::io::ErrorKind;
use std::path::Path;

use puffkin_data::attributes::Attributes;
use puffkin_data::custom_mob::{
    self, BedrockLook, Definition, JavaLook, Movement, Part, Sounds, Spawn,
};
use puffkin_data::entity::EntityType;
use puffkin_util::identifier::Identifier;
use serde_json::{Map, Value};
use tracing::error;

use super::block_loader::{field, number, only_has};
use super::item_loader::{Definitions, check_name, read_picture};
use super::read_json_file;
use crate::net::bedrock::custom_mobs;

/// What a mob can have besides its base.
const FIELDS: [&str; 6] = [
    "base",
    "attributes",
    "experience",
    "sounds",
    "spawns",
    "java",
];
const SOUND_FIELDS: [&str; 3] = ["ambient", "hurt", "death"];
const SPAWN_FIELDS: [&str; 3] = ["biomes", "weight", "count"];
const COUNT_FIELDS: [&str; 2] = ["min", "max"];
const JAVA_FIELDS: [&str; 3] = ["model", "scale", "parts"];
const PART_FIELDS: [&str; 3] = ["model", "pivot", "moves"];
/// Each one is an entity for the clients.
const MAX_PARTS: usize = 16;
/// The most mobs in a group, and the highest weight.
const MAX_SPAWN_NUMBER: i32 = 1 << 16;

const MODEL: &str = "the name of an item model";
/// Where a mob stands in its models.
const FEET: [f32; 3] = [8.0, 0.0, 8.0];

/// Adds the mobs. Leaves out broken ones.
pub fn add_mobs(definitions: Definitions) {
    for (name, (path, definition)) in definitions.0 {
        if let Err(e) = add(&name, &definition, &path) {
            error!("Couldn't load mob {name} from {}: {e}", path.display());
        }
    }
}

fn add(name: &str, json: &Value, file: &Path) -> Result<&'static EntityType, String> {
    check_name(name)?;
    let mut definition = parse(name, json)?;
    definition.bedrock_look = bedrock_look(name, &definition, file)?;
    custom_mob::add(name, definition)
}

/// What Bedrock players see, if the files for it are next to the definition.
fn bedrock_look(
    name: &str,
    definition: &Definition,
    file: &Path,
) -> Result<Option<BedrockLook>, String> {
    let read_json = |extension: &str| {
        let path = file.with_extension(extension);
        let json = match read_json_file(&path) {
            Ok(json) => json,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("its {extension} can't be read: {e}")),
        };
        serde_json::from_str(&json)
            .map(Some)
            .map_err(|e| format!("its {extension} is wrong: {e}"))
    };
    let picture = read_picture(&file.with_extension("png"))?;
    let model = read_json("geo.json")?;
    let animations = read_json("animation.json")?;
    match (picture, model) {
        (Some(picture), Some(model)) => {
            let attributes = &mut definition.attributes.iter();
            let scale = attributes.find(|(attribute, _)| *attribute == Attributes::SCALE);
            let scale = scale.map_or(1.0, |(_, scale)| *scale);
            custom_mobs::look(name, scale, picture, model, animations).map(Some)
        }
        (None, None) if animations.is_none() => Ok(None),
        (picture, _) => {
            let missing = picture.map_or("png", |_| "geo.json");
            Err(format!("Bedrock players can't see it without a {missing}"))
        }
    }
}

fn parse(mob: &str, definition: &Value) -> Result<Definition, String> {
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
    let java = field(fields, "java", "an object", Value::as_object)?;
    let java = java.map(|java| java_look(mob, base, java)).transpose()?;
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
        java_look: java,
        bedrock_look: None,
    })
}

fn java_look(
    mob: &str,
    base: &EntityType,
    fields: &Map<String, Value>,
) -> Result<JavaLook, String> {
    only_has(fields, &JAVA_FIELDS)?;
    if [&EntityType::CAMEL, &EntityType::CAMEL_HUSK].contains(&base) {
        // The client moves each display to another seat.
        return Err(format!("a {} can't have a java look", base.resource_name));
    }
    let model = field(fields, "model", MODEL, identifier)?.unwrap_or_else(|| {
        let (namespace, path) = mob.split_once(':').unwrap_or_default();
        format!("{namespace}:entity/{path}").into()
    });
    let body = Part {
        model,
        pivot: FEET,
        movement: None,
    };
    let scale = field(fields, "scale", "a number above 0", |value| {
        number(value).filter(|scale| *scale > 0.0)
    })?;
    let parts = field(
        fields,
        "parts",
        &format!("a list of at most {MAX_PARTS}"),
        |parts| parts.as_array().filter(|parts| parts.len() <= MAX_PARTS),
    )?;
    let parts = parts.into_iter().flatten().map(part);
    Ok(JavaLook {
        scale: scale.unwrap_or(1.0),
        parts: std::iter::once(Ok(body))
            .chain(parts)
            .collect::<Result<_, _>>()?,
    })
}

fn part(value: &Value) -> Result<Part, String> {
    let fields = value
        .as_object()
        .ok_or("each of parts has to be an object")?;
    only_has(fields, &PART_FIELDS)?;
    let pivot = field(fields, "pivot", "three numbers", |value| {
        let pivot: Option<Vec<_>> = value.as_array()?.iter().map(number).collect();
        pivot?.try_into().ok()
    })?;
    let moves = field(
        fields,
        "moves",
        "head, walk or walk_opposite",
        |value| match value.as_str()? {
            "head" => Some(Movement::Head),
            "walk" => Some(Movement::Walk),
            "walk_opposite" => Some(Movement::WalkOpposite),
            _ => None,
        },
    )?;
    Ok(Part {
        model: field(fields, "model", MODEL, identifier)?.ok_or("each of parts needs a model")?,
        pivot: pivot.ok_or("each of parts needs a pivot, the point that it turns around")?,
        movement: Some(moves.ok_or("each of parts needs moves: head, walk or walk_opposite")?),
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
    use crate::data::datapack::item_loader::PNG_SIGNATURE;

    #[test]
    fn a_mob_has_what_its_pack_says() {
        let golem = parse(
            "demo:golem",
            &json!({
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
            }),
        );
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
            java_look: None,
            bedrock_look: None,
        };
        assert_eq!(golem, Ok(expected));
        let plain = parse("demo:plain", &json!({"base": "zombie"}));
        assert_eq!(plain, Ok(Definition::of(&EntityType::ZOMBIE)));
    }

    #[test]
    fn a_mob_has_the_models_of_its_pack() {
        let look = |java: Value| {
            let definition = json!({"base": "zombie", "java": java});
            parse("demo:big/golem", &definition).unwrap().java_look
        };
        let part = |model: &str, pivot, movement| Part {
            model: model.into(),
            pivot,
            movement,
        };
        let plain = JavaLook {
            scale: 1.0,
            parts: vec![part("demo:entity/big/golem", FEET, None)],
        };
        assert_eq!(look(json!({})), Some(plain));
        let moving = look(json!({
            "model": "demo:golem",
            "scale": 1.5,
            "parts": [
                {"model": "demo:golem_head", "pivot": [8, 24, 8], "moves": "head"},
                {"model": "demo:golem_leg", "pivot": [10.5, 12, 8], "moves": "walk_opposite"},
            ],
        }));
        let parts = vec![
            part("demo:golem", FEET, None),
            part("demo:golem_head", [8.0, 24.0, 8.0], Some(Movement::Head)),
            part(
                "demo:golem_leg",
                [10.5, 12.0, 8.0],
                Some(Movement::WalkOpposite),
            ),
        ];
        assert_eq!(moving, Some(JavaLook { scale: 1.5, parts }));
    }

    #[test]
    fn bedrock_players_see_the_files_next_to_a_mob() {
        let pack = tempfile::tempdir().unwrap();
        let folder = pack.path().join("data/files/entity");
        std::fs::create_dir_all(&folder).unwrap();
        let write = |name: &str, data: &[u8]| std::fs::write(folder.join(name), data).unwrap();
        let model = json!({
            "format_version": "1.12.0",
            "minecraft:geometry": [{ "description": {}, "bones": [] }],
        });
        let with_scale = json!({"base": "cow", "attributes": {"scale": 2}});
        write("golem.json", with_scale.to_string().as_bytes());
        write("golem.png", PNG_SIGNATURE);
        write("golem.geo.json", model.to_string().as_bytes());
        write("golem.animation.json", br#"{"animations": {}}"#);
        write("plain.json", br#"{"base": "cow"}"#);
        write("half.json", br#"{"base": "cow"}"#);
        write("half.png", PNG_SIGNATURE);

        let mut mobs = Definitions::default();
        assert_eq!(mobs.read_pack(pack.path(), "entity"), 3);
        add_mobs(mobs);
        let golem = EntityType::from_name("files:golem").unwrap();
        let files = &golem.bedrock_look().unwrap().files;
        assert_eq!(&*files["textures/entity/files.golem.png"], PNG_SIGNATURE);
        let entity: Value =
            serde_json::from_slice(&files["entity/files.golem.entity.json"]).unwrap();
        let description = &entity["minecraft:client_entity"]["description"];
        assert_eq!(description["scripts"]["scale"], "2");
        let plain = EntityType::from_name("files:plain").unwrap();
        assert_eq!(plain.bedrock_look(), None);
        assert!(EntityType::from_name("files:half").is_none());
    }

    #[test]
    fn tells_what_is_wrong_with_a_mob() {
        let error = |fields: Value| {
            let mut definition = json!({"base": "cow"});
            let fields = fields.as_object().unwrap().clone();
            definition.as_object_mut().unwrap().extend(fields);
            parse("demo:wrong", &definition).unwrap_err()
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
        let java = |java: Value| error(json!({ "java": java }));
        assert!(java(json!({"scale": 0})).contains("a number above 0"));
        assert!(java(json!({"model": "A b"})).contains("an item model"));
        let part = |part: Value| java(json!({ "parts": [part] }));
        assert!(part(json!({"pivot": [1, 2, 3], "moves": "head"})).contains("needs a model"));
        assert!(part(json!({"model": "a", "moves": "head"})).contains("needs a pivot"));
        assert!(part(json!({"model": "a", "pivot": [1, 2]})).contains("three numbers"));
        assert!(part(json!({"model": "a", "pivot": [1, 2, 3]})).contains("needs moves"));
        assert!(error(json!({"base": "camel", "java": {}})).contains("can't have a java look"));
    }
}
