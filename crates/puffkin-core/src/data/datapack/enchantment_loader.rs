//! The enchantments of data packs, put in use together with the built-in ones.

use std::collections::HashMap;

use puffkin_data::enchantment::Enchantment;
use puffkin_data::registry::RegistryEntryData;
use puffkin_data::tag::RegistryKey;
use serde_json::Value;
use tracing::error;

use super::dynamic_registry_loader::{
    for_clients, json_to_registry_nbt_bytes, merge_dynamic_registry_entries,
};
use super::dynamic_registry_manager::DynamicRegistry;

pub const REGISTRY: &str = "minecraft:enchantment";

/// The effects that clients run too.
const CLIENT_EFFECTS: [&str; 6] = [
    "attributes",
    "crossbow_charge_time",
    "crossbow_charging_sounds",
    "prevent_armor_change",
    "trident_sound",
    "trident_spin_attack_strength",
];

/// The `definition` of the enchantment `name` for clients. The other effects are left out: only
/// the server needs them, and a client leaves over a condition it cannot read.
pub fn client_entry(name: &str, definition: &Value) -> RegistryEntryData {
    let mut definition = definition.clone();
    if let Some(Value::Object(effects)) = definition.get_mut("effects") {
        effects.retain(|effect, _| {
            CLIENT_EFFECTS.contains(&effect.strip_prefix("minecraft:").unwrap_or(effect))
        });
    }
    RegistryEntryData {
        entry_id: name.to_owned(),
        data: Some(for_clients(json_to_registry_nbt_bytes(&definition))),
    }
}

/// The `vanilla` registry with `definitions` (by full name) on top, and its enchantments by id.
///
/// Leaves out what [`Enchantment::parse`] refuses. A built-in enchantment is then back to what
/// it was.
pub fn resolve(
    vanilla: &DynamicRegistry,
    mut definitions: HashMap<String, Value>,
    tag_exists: impl Fn(RegistryKey, &str) -> bool,
) -> (DynamicRegistry, Vec<&'static Enchantment>) {
    loop {
        let entries = definitions
            .iter()
            .map(|(name, definition)| (name.clone(), client_entry(name, definition)))
            .collect::<HashMap<_, _>>();
        let registry = DynamicRegistry::new(
            REGISTRY.to_owned(),
            merge_dynamic_registry_entries(&vanilla.entries, &entries),
        );
        let mut enchantments = Vec::with_capacity(registry.len());
        let mut refused = Vec::new();
        for (id, entry) in registry.entries.iter().enumerate() {
            let name = if entry.entry_id.contains(':') {
                entry.entry_id.clone()
            } else {
                format!("minecraft:{}", entry.entry_id)
            };
            match definitions.get(&name) {
                None => enchantments.extend(Enchantment::BUILT_IN.get(id)),
                Some(definition) => match read(id, &name, definition, &registry, &tag_exists) {
                    Ok(enchantment) => enchantments.push(enchantment),
                    Err(e) => {
                        error!("Couldn't load enchantment {name}: {e}");
                        refused.push(name);
                    }
                },
            }
        }
        if refused.is_empty() {
            return (registry, enchantments);
        }
        // The ids move up when one is left out.
        for name in refused {
            definitions.remove(&name);
        }
    }
}

/// Reads the `definition` of the enchantment `name`, which gets `id` in `registry`.
pub fn read(
    id: usize,
    name: &str,
    definition: &Value,
    registry: &DynamicRegistry,
    tag_exists: &impl Fn(RegistryKey, &str) -> bool,
) -> Result<&'static Enchantment, String> {
    let id = u8::try_from(id).map_err(|_| "there are more than 256 enchantments")?;
    if let Some(tag) = missing_tag(definition, tag_exists) {
        return Err(format!("there is no tag {tag}"));
    }
    let enchantment = Enchantment::parse(id, name, definition, |name| {
        registry
            .get_raw_id(name)
            .and_then(|id| u16::try_from(id).ok())
    })?;
    Ok(Box::leak(Box::new(enchantment)))
}

/// A tag that `definition` needs and that does not exist.
fn missing_tag<'a>(
    definition: &'a Value,
    exists: &impl Fn(RegistryKey, &str) -> bool,
) -> Option<&'a str> {
    match definition {
        Value::Array(values) => values.iter().find_map(|value| missing_tag(value, exists)),
        Value::Object(fields) => fields.iter().find_map(|(field, value)| {
            let field = field.strip_prefix("minecraft:").unwrap_or(field);
            let registry = match field {
                "description" => return None,
                "supported_items" | "primary_items" | "items" => RegistryKey::Item,
                "blocks" | "immune_blocks" | "tag" => RegistryKey::Block,
                "fluids" => RegistryKey::Fluid,
                "entity" | "entity_type" => RegistryKey::EntityType,
                _ => return missing_tag(value, exists),
            };
            let Some(name) = value.as_str() else {
                return missing_tag(value, exists);
            };
            let tag = match name.strip_prefix('#') {
                Some(tag) => tag,
                None if field == "tag" => name,
                None => return None,
            };
            let exists = if tag.contains(':') {
                exists(registry, tag)
            } else {
                exists(registry, &format!("minecraft:{tag}"))
            };
            (!exists).then_some(name)
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::datapack::dynamic_registry_loader::json_to_nbt_tag;
    use crate::data::datapack::dynamic_registry_manager::DynamicRegistryManager;
    use puffkin_data::item::Item;
    use puffkin_data::tag::get_latest_map;
    use puffkin_nbt::Nbt;
    use puffkin_nbt::deserializer::{NbtReadHelperJava, NbtStreamReader};
    use puffkin_nbt::tag::NbtTag;
    use serde_json::json;

    fn definition(supported_items: &str) -> Value {
        json!({
            "description": "Life Steal",
            "supported_items": supported_items,
            "weight": 2,
            "max_level": 3,
            "min_cost": {"base": 10, "per_level_above_first": 5},
            "max_cost": {"base": 40, "per_level_above_first": 5},
            "anvil_cost": 4,
            "slots": ["mainhand"],
            "exclusive_set": "test:b"
        })
    }

    fn resolved(
        definitions: impl IntoIterator<Item = (&'static str, Value)>,
    ) -> (DynamicRegistry, Vec<&'static Enchantment>) {
        let vanilla = DynamicRegistry::new(
            REGISTRY.to_owned(),
            DynamicRegistryManager::default().get_registry_entries(REGISTRY),
        );
        let definitions = definitions
            .into_iter()
            .map(|(name, definition)| (name.to_owned(), definition))
            .collect();
        resolve(&vanilla, definitions, |registry, tag| {
            get_latest_map(registry).contains_key(tag)
        })
    }

    #[test]
    fn clients_only_get_the_effects_they_run() {
        let mut full = definition("minecraft:stick");
        let mut sent = full.clone();
        full["effects"] = json!({
            "minecraft:prevent_armor_change": {},
            "crossbow_charge_time": {"type": "add", "value": -0.25},
            "minecraft:tick": [{"effect": {}, "requirements": {"type": "test:unknown"}}]
        });
        sent["effects"] = json!({
            "minecraft:prevent_armor_change": {},
            "crossbow_charge_time": {"type": "add", "value": -0.25}
        });
        let entry = client_entry("test:a", &full);
        let decoded = entry.data.map(|data| {
            let mut cursor = std::io::Cursor::new(data);
            let mut reader = NbtReadHelperJava::new(NbtStreamReader(&mut cursor));
            Nbt::read_unnamed(&mut reader).unwrap().root_tag
        });
        let NbtTag::Compound(sent) = json_to_nbt_tag(&sent) else {
            panic!("a definition is a compound");
        };
        assert_eq!(decoded, Some(sent));
    }

    #[test]
    fn the_built_in_ones_are_at_their_ids() {
        let (registry, enchantments) = resolved([]);
        assert_eq!(registry.len(), Enchantment::BUILT_IN.len());
        for (id, enchantment) in enchantments.iter().enumerate() {
            assert_eq!(usize::from(enchantment.id), id);
            assert_eq!(
                registry.get_raw_id(enchantment.name),
                u32::try_from(id).ok()
            );
        }
    }

    #[test]
    fn a_refused_enchantment_does_not_shift_the_others() {
        let mut sharpness = definition("#minecraft:enchantable/bow");
        sharpness["max_level"] = json!(9);
        let (registry, enchantments) = resolved([
            // An item tag of vanilla does not have to be one of blocks, and the other way round.
            ("test:a", definition("#minecraft:mineable/pickaxe")),
            ("test:b", definition("#minecraft:enchantable/sharp_weapon")),
            ("test:c", definition("minecraft:stick")),
            ("minecraft:sharpness", sharpness),
            ("minecraft:mending", json!({})),
        ]);

        let built_in = Enchantment::BUILT_IN.len();
        assert_eq!(enchantments.len(), built_in + 2);
        assert!(!registry.contains("test:a"));
        for (id, name) in [(built_in, "test:b"), (built_in + 1, "test:c")] {
            assert_eq!(registry.get_raw_id(name), u32::try_from(id).ok());
            assert_eq!(enchantments[id].name, name);
            assert_eq!(usize::from(enchantments[id].id), id);
        }
        let [b, c] = &enchantments[built_in..] else {
            panic!("expected both");
        };
        assert!(c.can_enchant(&Item::STICK) && !b.can_enchant(&Item::STICK));
        assert!(!c.are_compatible(b) && b.are_compatible(&Enchantment::MENDING));

        let changed = enchantments[usize::from(Enchantment::SHARPNESS.id)];
        assert_eq!(
            (changed.name, changed.max_level),
            ("minecraft:sharpness", 9)
        );
        assert!(changed.effects.damage.is_empty());
        let kept = enchantments[usize::from(Enchantment::MENDING.id)];
        assert_eq!(kept.max_level, Enchantment::MENDING.max_level);
        assert!(!kept.effects.repair_with_xp.is_empty());
    }

    #[test]
    fn ids_end_at_255() {
        let mut definition = definition("minecraft:stick");
        definition["exclusive_set"] = json!([]);
        let (registry, enchantments) = resolved((0..256).map(|i| {
            let name = &*format!("test:e{i:03}").leak();
            (name, definition.clone())
        }));
        assert_eq!(registry.len(), 256);
        assert_eq!(enchantments.len(), 256);
        assert_eq!(enchantments[255].id, 255);
    }
}
