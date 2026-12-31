//! Hovered items and entities. Since 1.20.3 a name the client does not know disconnects it, so
//! what it lacks is shown as text.

use puffkin_data::{
    Enchantment, data_component::DataComponent, data_component_impl::ItemNameImpl,
    entity::EntityType, item::Item, item_stack::ItemStack,
};
use puffkin_datafix::text::to_json;
use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};
use puffkin_util::version::JavaMinecraftVersion;

use super::{client_has_translation, downgrade, snbt_string, to_nbt};
use crate::remap::item_id_remap::{remap_item_id_for_version, remap_item_id_from_version};
use crate::translate::{
    enchantment, item::damaged_item_id, item::name::SUBSTITUTED_ITEM, item::nbt::nested_nbt,
};

/// Rewrites a current hover event with what the client knows, still in the current layout. Before
/// 1.20.5 the components of an item become the SNBT `tag`, before 1.13 its id a number with
/// `Damage`.
pub fn downgrade_contents(hover: &mut NbtCompound, version: JavaMinecraftVersion) {
    match hover.get_string("action") {
        Some("show_item") => item(hover, version),
        Some("show_entity") => {
            // Clients only read it as numbers since 1.20.3
            if let Some(uuid) = hover.get_uuid("uuid") {
                hover.put_string("uuid", uuid.to_string());
            }
            // Only a name to show before 1.16
            if version >= JavaMinecraftVersion::V_1_16 {
                entity(hover, version);
            }
        }
        _ => {}
    }
}

fn show_text(text: NbtTag) -> NbtCompound {
    let mut hover = NbtCompound::new();
    hover.put_string("action", "show_text".to_string());
    hover.put("value", text);
    hover
}

fn item(hover: &mut NbtCompound, version: JavaMinecraftVersion) {
    let Some(stack) = ItemStack::read_item_stack(hover) else {
        let id = hover.get_string("id").unwrap_or_default().to_string();
        *hover = show_text(NbtTag::String(id.into()));
        return;
    };
    let components = hover.child_tags.remove("components");

    if version < JavaMinecraftVersion::V_1_13
        && let Some((id, damage)) = damaged_item_id(stack.item.id, version)
    {
        // Numbers are names too since 1.8
        if version < JavaMinecraftVersion::V_1_8 {
            hover.put_short("id", id.cast_signed());
        } else {
            hover.put_string("id", id.to_string());
        }
        hover.put_short("Damage", damage.cast_signed());
    } else if !client_has_item(stack.item, version) {
        *hover = show_text(to_nbt(&stack.translated_name(), &version));
        return;
    }

    if version >= JavaMinecraftVersion::V_1_20_5 {
        if let Some(NbtTag::Compound(components)) = components {
            hover.put_compound("components", item_components(components, version));
        }
        return;
    }
    let mut nbt = nested_nbt(&stack, version);
    nbt.child_tags.remove(SUBSTITUTED_ITEM);
    if !nbt.is_empty() {
        hover.put_string("tag", snbt(&NbtTag::Compound(nbt)));
    }
}

/// Whether the client has the item by the same name. Renamed ones have another translation.
pub fn client_has_item(item: &Item, version: JavaMinecraftVersion) -> bool {
    let client_id = remap_item_id_for_version(item.id, version);
    client_id != 0
        && remap_item_id_from_version(client_id, version) == item.id
        && item
            .components
            .iter()
            .find(|(id, _)| *id == DataComponent::ItemName)
            .and_then(|(_, name)| name.as_any().downcast_ref::<ItemNameImpl>())
            .is_some_and(|name| match name {
                ItemNameImpl::Key(key) => client_has_translation(key, version),
                ItemNameImpl::Text(_) => false,
            })
}

/// The names, lore and enchantments of an item.
// TODO: the other components; their NBT differs between versions
pub fn item_components(components: NbtCompound, version: JavaMinecraftVersion) -> NbtCompound {
    let is_json = version < JavaMinecraftVersion::V_1_21_5;
    let text = |mut text: NbtTag| {
        downgrade(&mut text, version);
        if is_json {
            text = NbtTag::String(to_json(&text).to_string().into());
        }
        text
    };
    let mut known = NbtCompound::new();
    for (key, value) in components.child_tags {
        let key = key.strip_prefix("minecraft:").unwrap_or(&key);
        let value = match (key, value) {
            ("custom_name" | "item_name", name) => text(name),
            ("lore", NbtTag::List(lines)) => NbtTag::List(lines.into_iter().map(text).collect()),
            ("enchantments" | "stored_enchantments", NbtTag::Compound(mut levels)) => {
                levels.child_tags.retain(|name, _| {
                    let name = name.strip_prefix("minecraft:").unwrap_or(name);
                    Enchantment::from_name(name).is_some_and(|current| {
                        enchantment::client_id(i16::from(current.id), version).is_some()
                    })
                });
                if is_json {
                    let mut list = NbtCompound::new();
                    list.put_compound("levels", levels);
                    levels = list;
                }
                NbtTag::Compound(levels)
            }
            _ => continue,
        };
        known.put(&format!("minecraft:{key}"), value);
    }
    known
}

fn entity(hover: &mut NbtCompound, version: JavaMinecraftVersion) {
    let id = hover.get_string("id").unwrap_or_default();
    let name = id.strip_prefix("minecraft:").unwrap_or(id);
    let key = format!("entity.minecraft.{name}");
    let is_current = EntityType::from_name(name).is_some();
    if is_current && client_has_translation(&key, version) {
        return;
    }

    // The lines of vanilla's `HoverEvent.EntityTooltipInfo`
    let mut kind = NbtCompound::new();
    if is_current {
        kind.put_string("translate", key);
    } else {
        kind.put_string("text", id.to_string());
    }
    let mut kind_line = NbtCompound::new();
    kind_line.put_string("translate", "gui.entity_tooltip.type".to_string());
    kind_line.put_list("with", vec![NbtTag::Compound(kind)]);
    let mut kind_line = NbtTag::Compound(kind_line);
    downgrade(&mut kind_line, version);

    let mut lines = Vec::new();
    if let Some(name) = hover.get("name") {
        lines.extend([name.clone(), NbtTag::String("\n".into())]);
    }
    lines.push(kind_line);
    if let Some(uuid) = hover.get_string("uuid") {
        lines.push(NbtTag::String(format!("\n{uuid}").into()));
    }
    let mut tooltip = NbtCompound::new();
    tooltip.put_string("text", String::new());
    tooltip.put_list("extra", lines);
    *hover = show_text(NbtTag::Compound(tooltip));
}

/// SNBT every version can read, with double quotes only.
fn snbt(tag: &NbtTag) -> String {
    match tag {
        NbtTag::Compound(compound) => {
            let entry = |(key, value)| format!("{key}:{}", snbt(value));
            let entries: Vec<_> = compound.child_tags.iter().map(entry).collect();
            format!("{{{}}}", entries.join(","))
        }
        NbtTag::List(list) => {
            let entries: Vec<_> = list.iter().map(snbt).collect();
            format!("[{}]", entries.join(","))
        }
        NbtTag::String(text) => snbt_string(text),
        number => number.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use JavaMinecraftVersion as V;
    use puffkin_util::text::{
        TextComponent,
        hover::{HoverEvent, ItemComponents},
    };
    use serde_json::json;

    use super::*;

    fn hover(event: HoverEvent, version: V) -> serde_json::Value {
        let text = to_json(&to_nbt(
            &TextComponent::text("x").hover_event(event),
            &version,
        ));
        let key = if version < V::V_1_21_5 {
            "hoverEvent"
        } else {
            "hover_event"
        };
        text[key].clone()
    }

    fn item(id: &'static str, components: Option<serde_json::Value>) -> HoverEvent {
        HoverEvent::ShowItem {
            id: id.into(),
            count: Some(1),
            components: components.map(ItemComponents),
        }
    }

    #[test]
    fn items_the_client_lacks_are_text() {
        let name = |key: &str, text: &str| json!({"translate": key, "fallback": text});
        assert_eq!(
            hover(item("minecraft:calcite_pillar", None), V::V_26_3),
            json!({
                "action": "show_text",
                "value": name("block.minecraft.calcite_pillar", "Calcite Pillar"),
            })
        );
        // Renamed from chain
        assert_eq!(
            hover(item("minecraft:iron_chain", None), V::V_1_21_4),
            json!({
                "action": "show_text",
                "contents": name("block.minecraft.iron_chain", "Iron Chain"),
            })
        );
        assert_eq!(
            hover(item("minecraft:iron_chain", None), V::V_1_21_9)["id"],
            "minecraft:iron_chain"
        );
    }

    #[test]
    fn items_have_the_clients_layout() {
        let sword = || {
            let components = json!({
                "minecraft:custom_name": {"text": "Edge", "color": "red"},
                "minecraft:enchantments": {"minecraft:sharpness": 5},
                "minecraft:rarity": "epic",
            });
            item("minecraft:diamond_sword", Some(components))
        };
        assert_eq!(
            hover(sword(), V::V_1_21_5)["components"],
            json!({
                "minecraft:custom_name": {"text": "Edge", "color": "red"},
                "minecraft:enchantments": {"minecraft:sharpness": 5},
            })
        );
        let components = &hover(sword(), V::V_1_20_5)["contents"]["components"];
        assert_eq!(
            components["minecraft:enchantments"],
            json!({"levels": {"minecraft:sharpness": 5}})
        );
        let name = components["minecraft:custom_name"].as_str().unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(name).unwrap(),
            json!({"text": "Edge", "color": "red"})
        );

        let contents = &hover(sword(), V::V_1_20)["contents"];
        assert_eq!(contents["id"], "minecraft:diamond_sword");
        let tag = contents["tag"].as_str().unwrap();
        for part in ["Enchantments:[{", r#"id:"minecraft:sharpness""#, "lvl:5s"] {
            assert!(tag.contains(part), "{tag}");
        }

        let start = |version| {
            let value = hover(item("minecraft:orange_wool", None), version);
            value["value"].as_str().unwrap().to_string()
        };
        assert_eq!(start(V::V_1_15), r#"{Count:1b,id:"minecraft:orange_wool"}"#);
        assert_eq!(start(V::V_1_12_2), r#"{Count:1b,id:"35",Damage:1s}"#);
        assert_eq!(start(V::V_1_7_6), "{Count:1b,id:35s,Damage:1s}");
    }

    #[test]
    fn entities_the_client_lacks_are_text() {
        let entity = |id: &'static str| HoverEvent::ShowEntity {
            id: id.into(),
            uuid: "00000000-0000-0000-0000-000000000001".into(),
            name: Some(vec![TextComponent::text("Bob").0]),
        };
        assert_eq!(hover(entity("player"), V::V_26_3)["id"], "player");
        assert_eq!(
            hover(entity("minecraft:oak_boat"), V::V_1_21)["contents"]["extra"],
            json!([
                "Bob",
                "\n",
                {
                    "translate": "gui.entity_tooltip.type",
                    "with": [{
                        "translate": "entity.minecraft.oak_boat",
                        "fallback": "Oak Boat",
                    }],
                },
                "\n00000000-0000-0000-0000-000000000001",
            ])
        );
    }
}
