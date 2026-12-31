//! Dialogs. Clients have had them since 1.21.6, always in the same layout, but they leave over a
//! text or an item that they don't know.

use puffkin_data::item::Item;
use puffkin_nbt::{Nbt, compound::NbtCompound, deserializer::NbtReadHelperJava, tag::NbtTag};
use puffkin_util::version::JavaMinecraftVersion;

use crate::legacy::text;

/// Rewrites the network NBT of a dialog with what the client knows. `None` if it can't be read.
#[must_use]
pub fn from_current(nbt: &[u8], version: JavaMinecraftVersion) -> Option<Vec<u8>> {
    let mut cursor = std::io::Cursor::new(nbt);
    let mut dialog = Nbt::read_unnamed(&mut NbtReadHelperJava::new(&mut cursor)).ok()?;
    compound(&mut dialog.root_tag, version);
    Some(dialog.write_unnamed().to_vec())
}

/// Dialogs, their inputs and their buttons don't share a field with another meaning.
fn compound(tag: &mut NbtCompound, version: JavaMinecraftVersion) {
    for (key, value) in &mut tag.child_tags {
        match key.as_ref() {
            "title" | "external_title" | "label" | "tooltip" | "display" | "contents" => {
                text::downgrade(value, version);
            }
            "body" => each(value, |element| body(element, version)),
            // What a button sends back
            "payload" | "additions" => {}
            _ => each(value, |inner| compound(inner, version)),
        }
    }
}

fn each(tag: &mut NbtTag, mut change: impl FnMut(&mut NbtCompound)) {
    match tag {
        NbtTag::Compound(compound) => change(compound),
        NbtTag::List(list) => {
            for tag in list {
                if let NbtTag::Compound(compound) = tag {
                    change(compound);
                }
            }
        }
        _ => {}
    }
}

/// An item that the client lacks becomes its description or its name.
fn body(element: &mut NbtCompound, version: JavaMinecraftVersion) {
    if let Some(description) = element.child_tags.get_mut("description") {
        match description {
            NbtTag::Compound(message) if message.has("contents") => compound(message, version),
            message => text::downgrade(message, version),
        }
    }
    let Some(item) = element.child_tags.remove("item") else {
        compound(element, version);
        return;
    };
    let mut item = match item {
        NbtTag::Compound(item) => item,
        // Only current clients read a name alone
        id => {
            let mut item = NbtCompound::new();
            item.put("id", id);
            item
        }
    };
    let current = item.get_string("id").and_then(Item::from_registry_key);
    if current.is_some_and(|current| text::hover::client_has_item(current, version)) {
        if let Some(NbtTag::Compound(components)) = item.child_tags.remove("components") {
            let components = text::hover::item_components(components, version);
            item.put_compound("components", components);
        }
        element.put_compound("item", item);
        return;
    }
    let description = element.child_tags.remove("description");
    let mut message = match description {
        Some(NbtTag::Compound(message)) if message.has("contents") => message,
        description => {
            let name = || current.map(|item| text::to_nbt(&item.translated_name(), &version));
            let mut message = NbtCompound::new();
            message.put("contents", description.or_else(name).unwrap_or("".into()));
            message
        }
    };
    message.put("type", "minecraft:plain_message");
    *element = message;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(text: &str) -> NbtTag {
        let mut component = NbtCompound::new();
        component.put("text", text);
        component.into()
    }

    fn shown(item: impl Into<NbtTag>, version: JavaMinecraftVersion) -> NbtCompound {
        let mut element = NbtCompound::new();
        element.put("type", "minecraft:item");
        element.put("item", item);
        element.put("description", text("Buy one"));
        let mut dialog = NbtCompound::new();
        dialog.put_list("body", vec![element.into()]);
        let dialog = from_current(&Nbt::from(dialog).write_unnamed(), version).unwrap();
        let mut cursor = std::io::Cursor::new(&dialog[..]);
        let dialog = Nbt::read_unnamed(&mut NbtReadHelperJava::new(&mut cursor)).unwrap();
        match dialog.root_tag.get_list("body") {
            Some([NbtTag::Compound(element)]) => element.clone(),
            body => panic!("{body:?}"),
        }
    }

    #[test]
    fn items_that_the_client_lacks_become_text() {
        let mut stone = NbtCompound::new();
        stone.put("id", "minecraft:stone");
        let mut components = NbtCompound::new();
        components.put("minecraft:lore", NbtTag::List(vec![text("Hard")]));
        let mut known = stone.clone();
        known.put_compound("components", components.clone());
        components.put("minecraft:future", 1);
        let mut item = stone.clone();
        item.put_compound("components", components);

        let version = JavaMinecraftVersion::V_1_21_6;
        assert_eq!(shown(item, version).get_compound("item"), Some(&known));
        let element = shown("minecraft:stone", version);
        assert_eq!(element.get_compound("item"), Some(&stone));

        let mut message = NbtCompound::new();
        message.put("type", "minecraft:plain_message");
        message.put("contents", text("Buy one"));
        // Since 1.21.9
        assert_eq!(shown("minecraft:copper_torch", version), message);
    }
}
