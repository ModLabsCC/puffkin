//! The `block` folders of data packs, see [`puffkin_data::custom_block`].

use std::collections::BTreeMap;
use std::path::{Component, Path};

use puffkin_data::custom_block::{self, Definition, Pictures, Sides};
use puffkin_data::custom_item;
use puffkin_data::item::Item;
use puffkin_data::{Block, Property};
use puffkin_util::identifier::Identifier;
use serde_json::{Map, Value, json};
use tracing::{error, warn};

use super::item_loader::{self, Definitions, check_name, read_picture};
use crate::net::bedrock::custom_blocks::can_have_pictures;

/// What a block can have besides its base.
const FIELDS: [&str; 9] = [
    "base",
    "hardness",
    "blast_resistance",
    "light",
    "requires_tool",
    "sound",
    "map_color",
    "java",
    "bedrock",
];
const JAVA_FIELDS: [&str; 2] = ["block", "display"];
const BEDROCK_FIELDS: [&str; 2] = ["textures", "variants"];
/// The sides with their own picture, in the order of [`Sides`].
const SIDES: [&str; 6] = ["down", "up", "north", "south", "west", "east"];
/// What stands for several sides.
const SIDE_GROUPS: [(&str, &[usize]); 2] = [("all", &[0, 1, 2, 3, 4, 5]), ("side", &[2, 3, 4, 5])];
const MAX_LIGHT: u64 = 15;

/// Adds the blocks with their items. Leaves out broken ones. The items of the packs have to be
/// there, because a block uses the one with its name.
pub fn add_blocks(definitions: Definitions) {
    for (name, (path, definition)) in definitions.0 {
        if let Err(e) = add(&name, &definition, &path) {
            error!("Couldn't load block {name} from {}: {e}", path.display());
        }
    }
}

fn add(name: &str, json: &Value, file: &Path) -> Result<&'static Block, String> {
    check_name(name)?;
    let mut definition = parse(json)?;
    let pictures = pictures(name, json.get("bedrock"), file, definition.base)?;
    definition.pictures = pictures.filter(|_| {
        let used = can_have_pictures(definition.base);
        if !used {
            warn!("Bedrock players see block {name} as its base, which can't have pictures there");
        }
        used
    });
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
        pictures: None,
    })
}

/// The pictures for Bedrock players, if the block has any: those that the field `bedrock` names,
/// or the one next to the file.
fn pictures(
    name: &str,
    bedrock: Option<&Value>,
    file: &Path,
    base: &Block,
) -> Result<Option<Pictures>, String> {
    let none = Map::new();
    let fields = bedrock.map_or(Some(&none), Value::as_object);
    let fields = fields.ok_or("bedrock has to be an object")?;
    only_has(fields, &BEDROCK_FIELDS)?;
    let (namespace, path) = name.split_once(':').unwrap_or_default();
    let sides = match fields.get("textures") {
        Some(textures) => read_sides(textures, namespace)?,
        None if bedrock.is_none() && !file.with_extension("png").exists() => return Ok(None),
        None => std::array::from_fn(|_| Some(name.into())),
    };
    if let Some(side) = sides.iter().position(Option::is_none) {
        return Err(format!("textures needs all or {}", SIDES[side]));
    }
    let variants = field(fields, "variants", "an object", Value::as_object)?;
    let mut variants = variants
        .into_iter()
        .flatten()
        .map(|(state, textures)| Ok((properties(base, state)?, read_sides(textures, namespace)?)))
        .collect::<Result<Vec<_>, String>>()?;
    // Those for fewer states win.
    variants.sort_by_key(|(properties, _)| properties.len());

    let folder = file.ancestors().nth(path.matches('/').count() + 1);
    let folder = folder.ok_or("it is in no folder")?;
    let mut files = BTreeMap::new();
    let all = variants.iter().map(|(_, sides)| sides).chain([&sides]);
    for texture in all.flatten().flatten() {
        if files.contains_key(texture) {
            continue;
        }
        let (_, path) = texture.split_once(':').unwrap_or_default();
        let picture = read_picture(&folder.join(format!("{path}.png")))?;
        let picture = picture.ok_or_else(|| format!("there is no picture {path}.png"))?;
        files.insert(texture.clone(), picture);
    }
    Ok(Some(Pictures {
        files,
        sides,
        variants,
    }))
}

/// Reads `{"all": "machine", "up": "machine_top"}`. The name of a side counts more than those of
/// several.
fn read_sides(textures: &Value, namespace: &str) -> Result<Sides, String> {
    let textures = textures.as_object().ok_or("textures has to be an object")?;
    let known: Vec<_> = (SIDE_GROUPS.iter().map(|(name, _)| *name))
        .chain(SIDES)
        .collect();
    only_has(textures, &known)?;
    let mut sides = [const { None }; 6];
    let groups = SIDE_GROUPS
        .iter()
        .map(|(name, sides)| (*name, sides.to_vec()));
    let single = SIDES
        .iter()
        .enumerate()
        .map(|(side, name)| (*name, vec![side]));
    for (name, of_name) in groups.chain(single) {
        let texture = field(
            textures,
            name,
            "the path of a picture in the folder",
            |path| {
                let path = path.as_str()?;
                let mut parts = Path::new(path).components();
                let is_inside = parts.all(|part| matches!(part, Component::Normal(_)));
                (is_inside && Identifier::is_valid_path(path))
                    .then(|| format!("{namespace}:{path}").into_boxed_str())
            },
        )?;
        if texture.is_some() {
            for side in of_name {
                sides[side].clone_from(&texture);
            }
        }
    }
    Ok(sides)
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
    Ok((block, self::properties(block, properties)?))
}

/// Reads `facing=north, lit=true`.
fn properties(block: &Block, text: &str) -> Result<Vec<Property>, String> {
    let properties = text
        .split(',')
        .filter(|property| !property.is_empty())
        .map(|property| {
            let (key, value) = property.split_once('=')?;
            block.parse_property(key.trim(), value.trim()).ok()
        })
        .collect::<Option<Vec<_>>>();
    properties.ok_or_else(|| format!("{} has no state {text}", block.name))
}

#[cfg(test)]
mod tests {
    use super::super::item_loader::PNG_SIGNATURE;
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

    fn write(path: &Path, content: &[u8]) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }

    fn png(name: &str) -> Vec<u8> {
        [PNG_SIGNATURE, name.as_bytes()].concat()
    }

    #[test]
    fn a_block_has_pictures_for_bedrock() {
        let pack = tempfile::tempdir().unwrap();
        let folder = pack.path().join("data/pictures/block");
        let furnace = json!({
            "base": "furnace",
            "bedrock": {
                "textures": {"north": "gem/front", "all": "gem/side", "up": "top"},
                "variants": {
                    "facing=north, lit=true": {"up": "gem/side"},
                    "lit=true": {"north": "gem/front_on", "up": "gem/front_on"},
                },
            },
        });
        for (name, definition) in [
            ("gem/plain", &json!({"base": "stone"})),
            ("gem/furnace", &furnace),
            ("gem/without", &json!({"base": "stone"})),
            ("gem/ladder", &json!({"base": "ladder"})),
        ] {
            let text = definition.to_string();
            write(&folder.join(format!("{name}.json")), text.as_bytes());
        }
        for name in [
            "gem/plain",
            "gem/ladder",
            "gem/front",
            "gem/front_on",
            "gem/side",
            "top",
        ] {
            write(&folder.join(format!("{name}.png")), &png(name));
        }
        let mut blocks = Definitions::default();
        assert_eq!(blocks.read_pack(pack.path(), "block"), 4);
        add_blocks(blocks);
        let block = |name: &str| Block::from_name(&format!("pictures:gem/{name}")).unwrap();
        let pictures = |name: &str| block(name).custom.unwrap().pictures();

        // The one next to the file
        let plain = pictures("plain").unwrap();
        let state = block("plain").default_state.id;
        assert_eq!(plain.of(state), ["pictures:gem/plain"; 6]);
        assert_eq!(*plain.files["pictures:gem/plain"], png("gem/plain"));
        assert_eq!(pictures("without"), None);
        // Players could not climb it
        assert_eq!(pictures("ladder"), None);

        let furnace = pictures("furnace").unwrap();
        assert_eq!(furnace.files.len(), 4);
        for (state, [up, front]) in [
            ("facing=south,lit=false", ["top", "gem/front"]),
            ("facing=south,lit=true", ["gem/front_on", "gem/front_on"]),
            ("facing=north,lit=true", ["gem/side", "gem/front_on"]),
        ] {
            let block = block("furnace");
            let properties = properties(block, state).unwrap().into_iter();
            let state = properties.fold(block.default_state.id, |state, property| {
                block.with_property(state, property).unwrap()
            });
            let sides = furnace.of(state);
            assert_eq!(sides[0], "pictures:gem/side");
            assert_eq!(sides[1], format!("pictures:{up}"));
            assert_eq!(sides[2], format!("pictures:{front}"));
        }
    }

    #[test]
    fn tells_what_is_wrong_with_pictures() {
        let pack = tempfile::tempdir().unwrap();
        let file = pack.path().join("block/broken.json");
        write(&file.with_file_name("there.png"), &png("there"));
        write(&pack.path().join("outside.png"), &png("outside"));
        let error = |bedrock: Value| {
            pictures("broken:broken", Some(&bedrock), &file, &Block::FURNACE)
                .err()
                .unwrap()
        };
        let with = |textures: Value| error(json!({ "textures": textures }));
        assert!(error(json!(true)).contains("bedrock has to be an object"));
        assert!(error(json!({"texture": {}})).contains("no field texture"));
        assert!(error(json!({})).contains("no picture broken.png"));
        assert!(with(json!({"all": "missing"})).contains("no picture missing.png"));
        assert!(with(json!({"side": "there", "up": "there"})).contains("needs all or down"));
        assert!(with(json!({"all": "there", "front": "there"})).contains("no field front"));
        for path in ["../outside", "/outside", "There"] {
            assert!(with(json!({ "all": path })).contains("the path of a picture"));
        }
        for (state, sides, message) in [
            ("lit=maybe", json!({}), "has no state lit=maybe"),
            ("lit=true", json!({"up": "gone"}), "no picture gone.png"),
        ] {
            let bedrock = json!({"textures": {"all": "there"}, "variants": {state: sides}});
            assert!(error(bedrock).contains(message));
        }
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
            assert!(add(name, &json!({"base": "stone"}), Path::new("")).is_err());
            assert_eq!(Item::from_registry_key(name), None);
        }
    }
}
