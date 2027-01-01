use std::{borrow::Cow, sync::OnceLock, vec};

use serde::{Deserialize, Serialize};

use super::{TextComponent, TextComponentBase, placeholder::visit};

/// An item's data component patch in a `show_item` hover event, kept as the
/// JSON it was given (`{"minecraft:enchantments":{"minecraft:sharpness":5}}`).
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(transparent)]
pub struct ItemComponents(pub serde_json::Value);

impl<'de> Deserialize<'de> for ItemComponents {
    /// Only a JSON object is a component patch.
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(deserializer)?;
        if value.is_object() {
            Ok(Self(value))
        } else {
            Err(serde::de::Error::custom(
                "show_item components must be an object",
            ))
        }
    }
}

impl std::hash::Hash for ItemComponents {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.0.to_string().hash(state);
    }
}

impl ItemComponents {
    /// Calls `change` for the names and the lore that may have placeholders.
    pub(super) fn change_texts(&mut self, change: &mut dyn FnMut(&mut TextComponentBase)) {
        let mut change = |json: &mut serde_json::Value| {
            if json.to_string().contains('%')
                && let Ok(mut text) = serde_json::from_value::<super::TextComponent>(json.clone())
            {
                change(&mut text.0);
                if let Ok(changed) = serde_json::to_value(text) {
                    *json = changed;
                }
            }
        };
        for name in ["minecraft:custom_name", "minecraft:item_name"] {
            if let Some(name) = self.0.get_mut(name) {
                change(name);
            }
        }
        if let Some(lore) = self
            .0
            .get_mut("minecraft:lore")
            .and_then(|lore| lore.as_array_mut())
        {
            lore.iter_mut().for_each(change);
        }
    }

    /// The components as an NBT compound, as the network writes them.
    #[must_use]
    pub fn to_nbt(&self) -> puffkin_nbt::tag::NbtTag {
        json_to_nbt(&self.0)
    }

    #[must_use]
    pub fn from_nbt(components: &puffkin_nbt::compound::NbtCompound) -> Self {
        let fields = components.child_tags.iter();
        let fields = fields.map(|(name, value)| (name.to_string(), nbt_to_json(value)));
        Self(serde_json::Value::Object(fields.collect()))
    }
}

pub(super) fn nbt_to_json(tag: &puffkin_nbt::tag::NbtTag) -> serde_json::Value {
    use puffkin_nbt::tag::NbtTag;
    match tag {
        NbtTag::End => serde_json::Value::Null,
        NbtTag::Byte(value) => (*value).into(),
        NbtTag::Short(value) => (*value).into(),
        NbtTag::Int(value) => (*value).into(),
        NbtTag::Long(value) => (*value).into(),
        NbtTag::Float(value) => (*value).into(),
        NbtTag::Double(value) => (*value).into(),
        NbtTag::String(value) => value.to_string().into(),
        NbtTag::ByteArray(values) => values.to_vec().into(),
        NbtTag::IntArray(values) => values.clone().into(),
        NbtTag::LongArray(values) => values.clone().into(),
        NbtTag::List(values) => values.iter().map(nbt_to_json).collect(),
        NbtTag::Compound(compound) => ItemComponents::from_nbt(compound).0,
    }
}

/// Turns an item that clients don't know, or that has such an item in its components, into one
/// that they do.
///
/// It gets the name and the components that differ from those of the item, and returns the same.
/// None for an item that clients know.
pub type ItemForClients =
    fn(&str, Option<&ItemComponents>) -> Option<(Cow<'static, str>, ItemComponents)>;
pub static ITEM_FOR_CLIENTS: OnceLock<ItemForClients> = OnceLock::new();

/// Changes the name and the components of an item that a text shows, and tells if it did.
pub type ItemChange<'a> =
    dyn FnMut(&mut Cow<'static, str>, &mut Option<ItemComponents>) -> bool + 'a;

impl TextComponent {
    /// Calls `change` for the items that players see when they point at parts of this text.
    /// Returns whether one changed.
    pub fn change_items(&mut self, change: &mut ItemChange) -> bool {
        let mut is_changed = false;
        visit(&mut self.0, &mut |component| {
            if let Some(HoverEvent::ShowItem { id, components, .. }) =
                &mut component.style.hover_event
            {
                is_changed |= change(id, components);
            }
        });
        is_changed
    }
}

/// JSON as NBT: whole numbers as the smallest integer tag that holds them.
#[must_use]
pub fn json_to_nbt(value: &serde_json::Value) -> puffkin_nbt::tag::NbtTag {
    use puffkin_nbt::tag::NbtTag;
    match value {
        serde_json::Value::Null => NbtTag::Compound(puffkin_nbt::compound::NbtCompound::new()),
        serde_json::Value::Bool(b) => NbtTag::Byte(i8::from(*b)),
        serde_json::Value::Number(n) => n.as_i64().map_or_else(
            || NbtTag::Double(n.as_f64().unwrap_or(0.0)),
            |i| {
                i8::try_from(i).map_or_else(
                    |_| {
                        i16::try_from(i).map_or_else(
                            |_| i32::try_from(i).map_or(NbtTag::Long(i), NbtTag::Int),
                            NbtTag::Short,
                        )
                    },
                    NbtTag::Byte,
                )
            },
        ),
        serde_json::Value::String(s) => NbtTag::String(s.clone().into_boxed_str()),
        serde_json::Value::Array(list) => NbtTag::List(list.iter().map(json_to_nbt).collect()),
        serde_json::Value::Object(map) => {
            let mut compound = puffkin_nbt::compound::NbtCompound::new();
            for (key, value) in map {
                compound.put(key, json_to_nbt(value));
            }
            NbtTag::Compound(compound)
        }
    }
}

/// Represents the hover event action in a chat component.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum HoverEvent {
    /// Displays a tooltip with the given text.
    ShowText {
        #[serde(deserialize_with = "super::short_form::one_component")]
        value: Vec<TextComponentBase>,
    },
    /// Shows an item.
    ShowItem {
        /// Resource identifier of the item.
        id: Cow<'static, str>,
        /// Number of the items in the stack.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        count: Option<i32>,
        /// The stack's data components (`minecraft:enchantments`, ...), as
        /// given.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        components: Option<ItemComponents>,
    },
    /// Shows an entity.
    ShowEntity {
        /// The entity's ID Entity Type.
        id: Cow<'static, str>,
        /// The entity's UUID
        /// The UUID cannot use `uuid::Uuid` because its serialization parses it into bytes, so its double bytes serialized.
        #[serde(deserialize_with = "super::short_form::uuid")]
        uuid: Cow<'static, str>,
        /// Optional custom name for the entity.
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "super::short_form::optional_component"
        )]
        name: Option<Vec<TextComponentBase>>,
    },
}

impl HoverEvent {
    /// The event with an item that clients know. They disconnect over any other.
    pub(super) fn for_client(&self) -> Cow<'_, Self> {
        if let Self::ShowItem {
            id,
            count,
            components,
        } = self
            && (components.is_some() || id.contains(':') && !id.starts_with("minecraft:"))
            && let Some(item_for_clients) = ITEM_FOR_CLIENTS.get()
            && let Some((id, components)) = item_for_clients(id, components.as_ref())
        {
            return Cow::Owned(Self::ShowItem {
                id,
                count: *count,
                components: Some(components),
            });
        }
        Cow::Borrowed(self)
    }

    /// Creates a new hover event that displays text.
    ///
    /// # Arguments
    /// - `text` – The text component to display in the tooltip.
    ///
    /// # Returns
    /// A `HoverEvent::ShowText` variant containing the provided text.
    #[must_use]
    pub fn show_text(text: TextComponent) -> Self {
        Self::ShowText {
            value: vec![text.0],
        }
    }

    /// Creates a new hover event that displays entity information.
    ///
    /// # Arguments
    /// - `uuid` – The entity's UUID as a string.
    /// - `kind` – The entity type identifier (e.g., "minecraft:pig").
    /// - `name` – Optional custom name for the entity.
    ///
    /// # Returns
    /// A `HoverEvent::ShowEntity` variant containing the entity information.
    pub fn show_entity<P: Into<Cow<'static, str>>>(
        uuid: P,
        kind: P,
        name: Option<TextComponent>,
    ) -> Self {
        Self::ShowEntity {
            id: kind.into(),
            uuid: uuid.into(),
            name: match name {
                Some(name) => Some(vec![name.0]),
                None => None,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn item_components_must_be_an_object() {
        assert!(serde_json::from_str::<ItemComponents>(r#"{"minecraft:damage":3}"#).is_ok());
        for bad in ["[]", r#""x""#, "3", "null", "true"] {
            assert!(
                serde_json::from_str::<ItemComponents>(bad).is_err(),
                "{bad}"
            );
        }
    }
}
