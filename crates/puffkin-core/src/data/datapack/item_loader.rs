//! The `item` folders of data packs, see [`puffkin_data::custom_item`].

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};

use puffkin_data::custom_item::{self, ComponentPatch};
use puffkin_data::data_component::DataComponent;
use puffkin_data::enchantment::Enchantment;
use puffkin_data::item::Item;
use puffkin_util::identifier::Identifier;
use serde_json::{Map, Value, json};
use tracing::{error, warn};

use super::recipe_loader::parse_result_stack;
use super::{is_subdirectory, read_json_file};
use crate::net::bedrock::custom_items::can_have_picture;

type Components = Map<String, Value>;

/// The components that can name other items.
const WITH_ITEMS: [DataComponent; 7] = [
    DataComponent::BundleContents,
    DataComponent::ChargedProjectiles,
    DataComponent::Container,
    DataComponent::PotDecorations,
    DataComponent::Repairable,
    DataComponent::SulfurCubeContent,
    DataComponent::UseRemainder,
];

/// The definitions of all packs by the name of the item or block. A later pack replaces an earlier
/// one.
#[derive(Default)]
pub struct Definitions(pub(super) BTreeMap<String, (PathBuf, Value)>);

pub(super) const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
const MAX_PICTURE_SIZE: u64 = 1 << 20;
/// How the files end that belong to the definition of a mob.
const FILES_OF_MOBS: [&str; 2] = [".geo.json", ".animation.json"];

impl Definitions {
    /// Reads the folder `kind` of each namespace in a pack and returns how many definitions it has.
    pub fn read_pack(&mut self, pack_path: &Path, kind: &str) -> usize {
        let mut count = 0;
        for namespace in std::fs::read_dir(pack_path.join("data"))
            .into_iter()
            .flatten()
            .flatten()
        {
            let name = namespace.file_name().to_string_lossy().into_owned();
            count += self.read_dir(&format!("{name}:"), &namespace.path().join(kind));
        }
        count
    }

    /// `prefix` is the name of those in `dir` up to the one of their file.
    fn read_dir(&mut self, prefix: &str, dir: &Path) -> usize {
        let mut count = 0;
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            let file_name = entry.file_name().to_string_lossy().into_owned();
            if is_subdirectory(&path) {
                count += self.read_dir(&format!("{prefix}{file_name}/"), &path);
            } else if let Some(name) = file_name.strip_suffix(".json")
                && !FILES_OF_MOBS.iter().any(|end| file_name.ends_with(end))
            {
                let json = read_json_file(&path).map_err(|e| e.to_string());
                match json.and_then(|json| serde_json::from_str(&json).map_err(|e| e.to_string())) {
                    Ok(definition) => {
                        self.0.insert(format!("{prefix}{name}"), (path, definition));
                        count += 1;
                    }
                    Err(e) => error!("Couldn't read {}: {e}", path.display()),
                }
            }
        }
        count
    }

    /// Adds the items, each after the ones it names. Leaves out broken ones.
    pub fn add_items(mut self) {
        while !self.0.is_empty() {
            let waits = |definition: &Value| {
                components(definition)
                    .into_iter()
                    .flat_map(items_in)
                    .any(|name| self.0.contains_key(name))
            };
            let ready: Vec<String> = self
                .0
                .iter()
                .filter(|(_, (_, definition))| !waits(definition))
                .map(|(name, _)| name.clone())
                .collect();
            if ready.is_empty() {
                break;
            }
            for name in ready {
                if let Some((path, definition)) = self.0.remove(&name)
                    && let Err(e) = add(&name, &definition, &path)
                {
                    error!("Couldn't load item {name} from {}: {e}", path.display());
                }
            }
        }
        for (name, (path, _)) in self.0 {
            let path = path.display();
            error!("Couldn't load item {name} from {path}: it needs an item that needs it too");
        }
    }
}

/// The components of a definition, if it has any.
fn components(definition: &Value) -> Option<&Components> {
    definition.get("components")?.as_object()
}

/// The names of the items in `components`.
fn items_in(components: &Components) -> Vec<&str> {
    fn collect<'a>(value: &'a Value, names: &mut Vec<&'a str>) {
        match value {
            Value::String(name) if !name.starts_with('#') => names.push(name),
            Value::Array(values) => values.iter().for_each(|value| collect(value, names)),
            Value::Object(fields) => {
                if let Some(Value::String(name)) = fields.get("id") {
                    names.push(name);
                    if let Some(Value::Object(components)) = fields.get("components") {
                        names.extend(items_in(components));
                    }
                } else {
                    fields.values().for_each(|value| collect(value, names));
                }
            }
            _ => {}
        }
    }
    let mut names = Vec::new();
    for (key, value) in components {
        if DataComponent::try_from_name(key).is_some_and(|id| WITH_ITEMS.contains(&id)) {
            collect(value, &mut names);
        }
    }
    names
}

fn vanilla(name: &str) -> &str {
    name.strip_prefix("minecraft:").unwrap_or(name)
}

/// The name with its namespace.
pub(super) fn full_name(name: &str) -> String {
    format!("minecraft:{}", vanilla(name))
}

/// Whether packs can add something with this name.
pub(super) fn check_name(name: &str) -> Result<(), String> {
    let (namespace, path) = name.split_once(':').unwrap_or(("", name));
    if !Identifier::is_valid_namespace(namespace) || !Identifier::is_valid_path(path) {
        return Err("names can only have a to z, 0 to 9, _, - and .".to_owned());
    }
    if namespace == "minecraft" {
        return Err("minecraft is only for the game itself, use a folder of your own".into());
    }
    Ok(())
}

fn add(name: &str, definition: &Value, file: &Path) -> Result<&'static Item, String> {
    check_name(name)?;
    let (base, patch) = parse(definition)?;
    let picture = read_picture(&file.with_extension("png"))?;
    let picture = picture.filter(|_| {
        let used = can_have_picture(base);
        if !used {
            warn!("Bedrock players see item {name} as its base, which can't have a picture there");
        }
        used
    });
    custom_item::add(name, base, patch, picture)
}

/// A picture for Bedrock players, if it is there.
pub(super) fn read_picture(path: &Path) -> Result<Option<Box<[u8]>>, String> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("its picture can't be read: {e}")),
    };
    let mut picture = Vec::new();
    file.take(MAX_PICTURE_SIZE + 1)
        .read_to_end(&mut picture)
        .map_err(|e| format!("its picture can't be read: {e}"))?;
    if picture.len() as u64 > MAX_PICTURE_SIZE {
        return Err("its picture is larger than 1 MiB".to_owned());
    }
    if !picture.starts_with(PNG_SIGNATURE) {
        return Err("its picture is no PNG".to_owned());
    }
    Ok(Some(picture.into()))
}

pub(super) fn parse(definition: &Value) -> Result<(&'static Item, ComponentPatch), String> {
    let fields = definition.as_object().ok_or("it has to be an object")?;
    if let Some(field) = fields
        .keys()
        .find(|key| !["base", "components"].contains(&key.as_str()))
    {
        return Err(format!(
            "there is no field {field}, only base and components"
        ));
    }
    let base = fields.get("base").and_then(Value::as_str);
    let base = base.ok_or("it needs a base, the item of the game that it works like")?;
    let base = Item::from_registry_key(vanilla(base))
        .filter(|item| item.custom.is_none() && *item != &Item::AIR)
        .ok_or_else(|| format!("its base {base} is no item of the game"))?;
    if fields
        .get("components")
        .is_some_and(|value| !value.is_object())
    {
        return Err("components has to be an object".to_owned());
    }
    for name in components(definition).into_iter().flat_map(items_in) {
        if Item::from_registry_key(vanilla(name)).is_none() {
            return Err(format!("there is no item {name}"));
        }
    }
    let mut patch = ComponentPatch::new();
    for (key, value) in components(definition).into_iter().flatten() {
        let id = DataComponent::try_from_name(key.trim_start_matches('!'))
            .ok_or_else(|| format!("there is no component {key}"))?;
        // Those of packs load later, because they can name items.
        if matches!(
            id,
            DataComponent::Enchantments | DataComponent::StoredEnchantments
        ) && let Some(name) = value
            .as_object()
            .into_iter()
            .flat_map(Map::keys)
            .find(|name| {
                let name = vanilla(name);
                Enchantment::BUILT_IN
                    .iter()
                    .all(|built_in| vanilla(built_in.name) != name)
            })
        {
            return Err(format!("{name} in {key} is no enchantment of the game"));
        }
        let stack = json!({"id": base.registry_key, "components": {key: value}});
        let stack = parse_result_stack(&stack).map(|stack| stack.patch);
        let Some([(_, component)]) = stack.and_then(|patch| <[_; 1]>::try_from(patch).ok()) else {
            return Err(format!("component {key} cannot be {value}"));
        };
        patch.push((id, component));
    }
    Ok((base, patch))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(files: &[(&str, &Value)]) -> usize {
        let pack = tempfile::tempdir().unwrap();
        for (name, definition) in files {
            let path = pack.path().join("data").join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, definition.to_string()).unwrap();
        }
        let mut definitions = Definitions::default();
        let count = definitions.read_pack(pack.path(), "item");
        definitions.add_items();
        count
    }

    fn error_of(definition: &Value) -> String {
        parse(definition).err().unwrap()
    }

    /// The components of every item, as the game itself writes them.
    #[test]
    fn reads_all_components_of_vanilla_items() {
        let items: Value =
            serde_json::from_str(include_str!("../../../../../assets/items.json")).unwrap();
        let mut wrong = BTreeMap::<&str, (usize, String)>::new();
        for (name, item) in items.as_object().unwrap() {
            let item_type = Item::from_registry_key(name).unwrap();
            if item_type == &Item::AIR {
                continue;
            }
            for (key, value) in item["components"].as_object().unwrap() {
                let id = DataComponent::try_from_name(key).unwrap();
                let default = item_type.components.iter().find(|(other, _)| *other == id);
                let read = parse(&json!({"base": name, "components": {key: value}}));
                let same = match (&read, default) {
                    (Ok((_, patch)), Some((_, default))) => {
                        patch[0].1.as_ref().unwrap().equal(*default)
                    }
                    _ => false,
                };
                if !same {
                    let entry = wrong.entry(key).or_insert_with(|| {
                        let read = read.map(|(_, patch)| patch[0].1.as_ref().unwrap().write_data());
                        let default = default.map(|(_, default)| default.write_data());
                        (0, format!("{name}: {value} is {read:?}, not {default:?}"))
                    });
                    entry.0 += 1;
                }
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn loads_items_after_those_they_name() {
        let ruby = json!({"base": "minecraft:emerald", "components": {
            "item_name": {"text": "Ruby", "color": "red"},
            "minecraft:max_stack_size": 16,
        }});
        // Both come before the ruby.
        let cake = json!({"base": "bread", "components": {"use_remainder": {"id": "load:ruby"}}});
        let pickaxe = json!({"base": "iron_pickaxe", "components": {
            "item_model": "load:gem/pickaxe",
            "repairable": {"items": ["load:ruby", "minecraft:emerald"]},
        }});
        let count = load(&[
            ("load/item/cake.json", &cake),
            ("load/item/gem/pickaxe.json", &pickaxe),
            ("load/item/ruby.json", &ruby),
            ("load/item/read_me.txt", &json!(1)),
            ("load/recipe/ruby.json", &json!(1)),
        ]);
        assert_eq!(count, 3);
        for (name, base) in [
            ("load:ruby", &Item::EMERALD),
            ("load:cake", &Item::BREAD),
            ("load:gem/pickaxe", &Item::IRON_PICKAXE),
        ] {
            assert_eq!(Item::from_registry_key(name).unwrap().base(), base);
        }
    }

    #[test]
    fn reads_the_picture_next_to_an_item() {
        let png = [PNG_SIGNATURE, b"the rest"].concat();
        let pack = tempfile::tempdir().unwrap();
        let dir = pack.path().join("data/picture/item/gem");
        std::fs::create_dir_all(&dir).unwrap();
        for (name, base, picture) in [
            ("ruby", "emerald", Some(png.as_slice())),
            ("plain", "emerald", None),
            ("bow", "bow", Some(&png)),
            ("text", "emerald", Some(b"no picture")),
        ] {
            let definition = json!({ "base": base }).to_string();
            std::fs::write(dir.join(format!("{name}.json")), definition).unwrap();
            if let Some(picture) = picture {
                std::fs::write(dir.join(format!("{name}.png")), picture).unwrap();
            }
        }
        let mut definitions = Definitions::default();
        assert_eq!(definitions.read_pack(pack.path(), "item"), 4);
        definitions.add_items();

        let picture = |name: &str| {
            let item = Item::from_registry_key(&format!("picture:gem/{name}"))?;
            Some(item.custom?.picture.as_deref())
        };
        assert_eq!(picture("ruby"), Some(Some(png.as_slice())));
        assert_eq!(picture("plain"), Some(None));
        assert_eq!(picture("bow"), Some(None));
        assert_eq!(picture("text"), None);
    }

    #[test]
    fn leaves_out_broken_items() {
        let good = json!({"base": "stick"});
        let circle = |other| json!({"base": "stick", "components": {"use_remainder": other}});
        let unknown = json!({"base": "stick", "components": {"use_remainder": "broken:none"}});
        load(&[
            ("broken/item/good.json", &good),
            ("broken/item/Upper Case.json", &good),
            ("minecraft/item/ruby.json", &good),
            ("broken/item/a.json", &circle("broken:b")),
            ("broken/item/b.json", &circle("broken:a")),
            ("broken/item/unknown.json", &unknown),
            ("broken/item/list.json", &json!([])),
        ]);
        assert!(Item::from_registry_key("broken:good").is_some());
        for name in [
            "broken:Upper Case",
            "minecraft:ruby",
            "ruby",
            "broken:a",
            "broken:b",
            "broken:unknown",
            "broken:list",
        ] {
            assert_eq!(Item::from_registry_key(name), None, "{name}");
        }
    }

    #[test]
    fn tells_what_is_wrong() {
        let with = |key: &str, value: Value| {
            error_of(&json!({"base": "stick", "components": {key: value}}))
        };
        assert!(error_of(&json!({})).contains("needs a base"));
        assert!(error_of(&json!({"base": "ruby"})).contains("ruby is no item"));
        assert!(error_of(&json!({"base": "air"})).contains("air is no item"));
        assert!(error_of(&json!({"base": "stick", "name": 1})).contains("field name"));
        assert!(error_of(&json!({"base": "stick", "components": []})).contains("an object"));
        assert!(with("foods", json!({})).contains("no component foods"));
        assert!(with("max_stack_size", json!(100)).contains("max_stack_size cannot be 100"));
        assert!(with("food", json!("many")).contains("food cannot be"));
        assert!(with("!food", json!(1)).contains("!food cannot be"));
        assert!(with("enchantments", json!({"test:fire": 1})).contains("test:fire in"));
        assert!(with("repairable", json!({"items": "test:no"})).contains("no item test:no"));
        let removed = parse(&json!({"base": "apple", "components": {"!food": {}}}));
        assert!(removed.unwrap().1[0].1.is_none());
    }

    #[test]
    fn later_packs_replace_items_and_reloads_keep_them() {
        let pack = tempfile::tempdir().unwrap();
        let write = |pack_name: &str, size: u8| {
            let dir = pack.path().join(pack_name).join("data/again/item");
            std::fs::create_dir_all(&dir).unwrap();
            let ruby = json!({"base": "emerald", "components": {"max_stack_size": size}});
            std::fs::write(dir.join("ruby.json"), ruby.to_string()).unwrap();
        };
        let load = || {
            let mut definitions = Definitions::default();
            for name in ["a", "b"] {
                assert_eq!(definitions.read_pack(&pack.path().join(name), "item"), 1);
            }
            definitions.add_items();
            let ruby = Item::from_registry_key("again:ruby").unwrap();
            (
                ruby.id,
                puffkin_data::item_stack::ItemStack::new(1, ruby).get_max_stack_size(),
            )
        };
        write("a", 1);
        write("b", 2);
        let (id, size) = load();
        assert_eq!(size, 2);
        assert_eq!(load(), (id, 2));
        // Stacks in use keep their item until the server restarts.
        write("b", 3);
        assert_eq!(load(), (id, 2));
    }
}
