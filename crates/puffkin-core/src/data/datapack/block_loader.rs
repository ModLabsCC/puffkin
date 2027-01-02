//! The `block` folders of data packs, see [`puffkin_data::custom_block`].

use puffkin_data::custom_block::{self, Definition};
use puffkin_data::custom_item;
use puffkin_data::item::Item;
use puffkin_data::{Block, Property};
use serde_json::{Map, Value, json};
use tracing::error;

use super::item_loader::{self, Definitions, check_name};

/// What a block can have besides its base.
const FIELDS: [&str; 8] = [
    "base",
    "hardness",
    "blast_resistance",
    "light",
    "requires_tool",
    "sound",
    "map_color",
    "java",
];
const JAVA_FIELDS: [&str; 2] = ["block", "display"];
const MAX_LIGHT: u64 = 15;

/// Adds the blocks with their items. Leaves out broken ones. The items of the packs have to be
/// there, because a block uses the one with its name.
pub fn add_blocks(definitions: Definitions) {
    for (name, (path, definition)) in definitions.0 {
        if let Err(e) = add(&name, &definition) {
            error!("Couldn't load block {name} from {}: {e}", path.display());
        }
    }
}

fn add(name: &str, definition: &Value) -> Result<&'static Block, String> {
    check_name(name)?;
    let definition = parse(definition)?;
    let item = Item::from_registry_key(name).map_or_else(|| add_item(name), Ok)?;
    custom_block::add(name, item, definition)
}

/// The item of a block that no pack gives one. Its model and the key of its name are those that
/// the game would use.
fn add_item(name: &str) -> Result<&'static Item, String> {
    let key = name.replace([':', '/'], ".");
    let words = name.rsplit([':', '/']).next().unwrap_or(name).split('_');
    let words: Vec<String> = words
        .map(|word| {
            let (first, rest) = word.split_at(word.len().min(1));
            first.to_uppercase() + rest
        })
        .collect();
    // Clients would place a block before the server does.
    let (base, patch) =
        item_loader::parse(&json!({"base": Item::PAPER.registry_key, "components": {
            "item_model": name,
            "item_name": {"translate": format!("block.{key}"), "fallback": words.join(" ")},
        }}))?;
    custom_item::add(name, base, patch, None)
}

fn parse(definition: &Value) -> Result<Definition, String> {
    let fields = definition.as_object().ok_or("it has to be an object")?;
    only_has(fields, &FIELDS)?;
    let base = fields.get("base").and_then(Value::as_str);
    let base = base.ok_or("it needs a base, the block of the game that it works like")?;
    let base = Block::from_name(base)
        .filter(|block| block.can_be_base())
        .ok_or_else(|| format!("its base can't be {base}"))?;
    let none = Map::new();
    let java = field(fields, "java", "an object", Value::as_object)?.unwrap_or(&none);
    only_has(java, &JAVA_FIELDS)?;
    let on_java = field(java, "block", "the name of a block", Value::as_str)?;
    Ok(Definition {
        base,
        hardness: field(fields, "hardness", "at least 0, or -1", |value| {
            number(value).filter(|number| *number >= 0.0 || *number == -1.0)
        })?,
        blast_resistance: field(fields, "blast_resistance", "at least 0", |value| {
            number(value).filter(|number| *number >= 0.0)
        })?,
        light: field(fields, "light", "from 0 to 15", |value| {
            let light = value.as_u64().filter(|light| *light <= MAX_LIGHT)?;
            u8::try_from(light).ok()
        })?,
        requires_tool: field(fields, "requires_tool", "true or false", Value::as_bool)?,
        sound: field(fields, "sound", "a sound type such as metal", |value| {
            custom_block::sound_type(&item_loader::full_name(value.as_str()?))
        })?,
        map_color: field(fields, "map_color", "a color such as color_red", |value| {
            custom_block::map_color(value.as_str()?)
        })?,
        on_java: on_java.map(block_with_properties).transpose()?,
        has_display: field(java, "display", "true or false", Value::as_bool)?.unwrap_or(true),
    })
}

fn only_has(fields: &Map<String, Value>, known: &[&str]) -> Result<(), String> {
    let unknown = fields.keys().find(|key| !known.contains(&key.as_str()));
    unknown.map_or(Ok(()), |field| {
        let known = known.join(", ");
        Err(format!("there is no field {field}, only {known}"))
    })
}

/// Reads a field if it is there. `wanted` says what it has to be.
fn field<'a, T>(
    fields: &'a Map<String, Value>,
    name: &str,
    wanted: &str,
    read: impl FnOnce(&'a Value) -> Option<T>,
) -> Result<Option<T>, String> {
    let Some(value) = fields.get(name) else {
        return Ok(None);
    };
    read(value)
        .map(Some)
        .ok_or_else(|| format!("{name} has to be {wanted}, not {value}"))
}

fn number(value: &Value) -> Option<f32> {
    let number = value.as_f64()? as f32;
    number.is_finite().then_some(number)
}

/// Reads `note_block[note=3]`. Properties that aren't there are those of the block itself.
fn block_with_properties(text: &str) -> Result<(&'static Block, Vec<Property>), String> {
    let (name, properties) = match text.split_once('[') {
        Some((name, rest)) => {
            let properties = rest.strip_suffix(']');
            (name, properties.ok_or_else(|| format!("{text} has no ]"))?)
        }
        None => (text, ""),
    };
    let block = Block::from_name(name)
        .filter(|block| block.custom.is_none())
        .ok_or_else(|| format!("{name} is no block of the game"))?;
    let properties = properties
        .split(',')
        .filter(|property| !property.is_empty())
        .map(|property| {
            let (key, value) = property.split_once('=')?;
            block.parse_property(key.trim(), value.trim()).ok()
        })
        .collect::<Option<Vec<_>>>();
    properties
        .map(|properties| (block, properties))
        .ok_or_else(|| format!("there is no {text}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use puffkin_data::data_component_impl::{ItemModelImpl, ItemNameImpl};
    use puffkin_data::item_stack::ItemStack;

    fn error_of(definition: &Value) -> String {
        parse(definition).err().unwrap()
    }

    #[test]
    fn a_block_comes_with_an_item() {
        let pack = tempfile::tempdir().unwrap();
        let ore = json!({
            "base": "iron_ore",
            "hardness": 4.5,
            "light": 7,
            "sound": "metal",
            "map_color": "color_red",
            "java": {"block": "note_block[note=3, powered=true]", "display": false},
        });
        let lamp = json!({"base": "minecraft:redstone_lamp"});
        for (name, definition) in [
            ("block/gem/ruby_ore.json", &ore),
            ("block/lamp.json", &lamp),
            ("item/lamp.json", &json!({"base": "stick"})),
        ] {
            let path = pack.path().join("data/comes").join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, definition.to_string()).unwrap();
        }
        let [mut items, mut blocks] = [Definitions::default(), Definitions::default()];
        assert_eq!(items.read_pack(pack.path(), "item"), 1);
        assert_eq!(blocks.read_pack(pack.path(), "block"), 2);
        items.add_items();
        add_blocks(blocks);

        let ore = Block::from_name("comes:gem/ruby_ore").unwrap();
        let state = ore.default_state;
        assert_eq!(ore.base(), &Block::IRON_ORE);
        assert_eq!((ore.hardness, state.luminance), (4.5, 7));
        assert_eq!(state.get_sound_type().name, "minecraft:metal");
        assert_eq!(state.id.for_java().to_block(), &Block::NOTE_BLOCK);

        let item = Item::from_registry_key("comes:gem/ruby_ore").unwrap();
        assert_eq!((item.base(), item.id), (&Item::PAPER, ore.item_id));
        assert_eq!(Block::from_item(item), Some(ore));
        let stack = ItemStack::new(1, item);
        let model = stack.get_data_component::<ItemModelImpl>().unwrap();
        assert_eq!(model.id, "comes:gem/ruby_ore");
        let Some(ItemNameImpl::Text(name)) = stack.get_data_component::<ItemNameImpl>() else {
            panic!("no name");
        };
        assert_eq!(name.clone().get_text(), "Ruby Ore");

        let lamp = Block::from_name("comes:lamp").unwrap();
        let item = Block::from_item(Item::from_registry_key("comes:lamp").unwrap());
        assert_eq!(item, Some(lamp));
        assert_eq!(Item::from_id(lamp.item_id).unwrap().base(), &Item::STICK);
    }

    #[test]
    fn tells_what_is_wrong() {
        let with = |key: &str, value: Value| error_of(&json!({"base": "stone", key: value}));
        assert!(error_of(&json!([])).contains("an object"));
        assert!(error_of(&json!({})).contains("needs a base"));
        for base in ["ruby", "air", "water", "moving_piston", "redstone_wire"] {
            assert!(error_of(&json!({ "base": base })).contains("base can't be"));
        }
        assert!(with("strength", json!(1)).contains("no field strength"));
        assert!(with("hardness", json!(-2)).contains("at least 0, or -1"));
        assert!(with("hardness", json!("hard")).contains("hardness has to be"));
        assert!(with("blast_resistance", json!(-1)).contains("at least 0"));
        assert!(with("light", json!(16)).contains("from 0 to 15"));
        assert!(with("sound", json!("loud")).contains("a sound type"));
        assert!(with("map_color", json!("ruby")).contains("a color"));
        assert!(with("java", json!(true)).contains("java has to be an object"));
        assert!(with("java", json!({"blocks": 1})).contains("no field blocks"));
        for block in ["ruby", "note_block[note=3", "note_block[note=90]"] {
            let java = json!({ "block": block });
            assert!(!with("java", java).is_empty());
        }
        for name in ["minecraft:ruby", "loud:Ruby"] {
            assert!(add(name, &json!({"base": "stone"})).is_err());
            assert_eq!(Item::from_registry_key(name), None);
        }
    }
}
