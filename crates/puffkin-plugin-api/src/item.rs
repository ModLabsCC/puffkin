#![allow(async_fn_in_trait)]

//! Names of items and helpers for [`ItemStack`]s.
//!
//! # Your own items
//!
//! A plugin adds items with the data pack in its plugin file, see
//! [`data_pack!`](crate::data_pack). The file `data/my_plugin/item/ruby.json` is the item
//! `my_plugin:ruby`:
//!
//! ```json
//! {
//!   "base": "minecraft:emerald",
//!   "components": {
//!     "item_name": { "text": "Ruby", "color": "red" },
//!     "max_stack_size": 16
//!   }
//! }
//! ```
//!
//! It works like the vanilla item in `base` and has the components of that one, except for those
//! that the file sets. `"!minecraft:food": {}` takes one away. It is an item of its own in
//! recipes, tags and loot tables, and wherever a plugin names items:
//!
//! ```rust,ignore
//! use puffkin_plugin_api::{ItemStack, item::ItemStackExt};
//!
//! async fn is_ruby(stack: &ItemStack) -> bool {
//!     stack.matches_item("my_plugin:ruby").await
//! }
//!
//! let rubies = ItemStack::new("my_plugin:ruby", 3);
//! ```
//!
//! Players see the vanilla item with the name and the other components of yours. A picture of its
//! own takes a resource pack and the component `item_model` on Java. For Bedrock, put the PNG next
//! to the item, `data/my_plugin/item/ruby.png`. Players who are online while the item is added see
//! it when they join again. Items that work like a block, a bow, armor and a few others always look
//! like their base on Bedrock.
//!
//! A changed item takes a restart of the server. Items of a plugin that is gone stay where they
//! are, cannot be used and come back with the plugin.
//!
//! # Building an item
//!
//! [`Item`] puts together a stack with a name, enchantments and more, and takes a single call to
//! the server:
//!
//! ```rust,ignore
//! let sword = Item::of("diamond_sword")
//!     .name("<red>Fire sword")
//!     .lore(["<gray>Burns whoever it hits"])
//!     .enchant(Enchantment::Sharpness, 3)
//!     .unbreakable()
//!     .build();
//! ```
//!
//! # Items that do something
//!
//! [`Item::action`] writes the name of an action onto the item. What it does is up to the closure
//! that the plugin registers for this name in `on_load`, so it works again after a restart,
//! wherever the item is by then:
//!
//! ```rust,ignore
//! context.on_item_use("spawn", async |click| {
//!     click.player.teleport(SPAWN, None, None, click.player.get_world()).await;
//! });
//! let compass = Item::of("compass").name("<green>To the spawn").action("spawn").build();
//! ```

use crate::{
    Attribute, AttributeModifier, AttributeModifierSlot, Enchantment, TextComponent,
    common::NbtTree,
    data_components::DataComponent,
    host::item_stack::{
        ComponentValue, CustomDataValue, CustomEnchantmentValue, EnchantmentValue,
        ItemAttributeModifier, ItemProperties, ItemStack,
    },
    skin::Skin,
};

mod action;

pub use action::{ItemClick, ItemUse};

/// Trait for converting types into a valid Minecraft item registry key (e.g. `"minecraft:diamond"`).
pub trait IntoItemKey {
    /// Returns the namespaced item registry key.
    fn into_item_key(self) -> String;
}

impl IntoItemKey for &str {
    fn into_item_key(self) -> String {
        crate::keys::qualify(self)
    }
}

impl IntoItemKey for String {
    fn into_item_key(self) -> String {
        crate::keys::qualify(&self)
    }
}

impl IntoItemKey for &String {
    fn into_item_key(self) -> String {
        self.as_str().into_item_key()
    }
}

/// Extension trait providing helper constructors and utilities on `ItemStack`.
pub trait ItemStackExt {
    /// Creates an item stack from a plain name or a namespaced registry key.
    #[must_use]
    fn of(item: impl IntoItemKey, count: u8) -> Self;

    /// Checks if this item stack matches a given item (a plain name or namespaced identifier).
    #[must_use]
    async fn matches_item(&self, item: impl IntoItemKey) -> bool;
}

impl ItemStackExt for ItemStack {
    fn of(item: impl IntoItemKey, count: u8) -> Self {
        Self::new(&item.into_item_key(), count)
    }

    async fn matches_item(&self, item: impl IntoItemKey) -> bool {
        let expected = item.into_item_key();
        let actual = self.get_registry_key().await;
        let expected_clean = expected.strip_prefix("minecraft:").unwrap_or(&expected);
        let actual_clean = actual.strip_prefix("minecraft:").unwrap_or(&actual);
        expected_clean == actual_clean
    }
}

/// An item to put together, see the [module docs](self#building-an-item)
///
/// Whatever takes an [`ItemStack`] in this crate takes an `Item` too
#[must_use = "`build` makes the item"]
pub struct Item {
    key: String,
    count: u8,
    properties: ItemProperties,
}

impl Item {
    /// A single item with a plain name or a namespaced registry key
    pub fn of(item: impl IntoItemKey) -> Self {
        Self {
            key: item.into_item_key(),
            count: 1,
            properties: ItemProperties {
                name: None,
                lore: Vec::new(),
                enchantments: Vec::new(),
                custom_enchantments: Vec::new(),
                attribute_modifiers: Vec::new(),
                custom_data: Vec::new(),
                hidden: Vec::new(),
                components: Vec::new(),
            },
        }
    }

    /// A player head with a [`Skin`]
    pub fn head(skin: &Skin) -> Self {
        Self::of("player_head").component("profile", skin.profile())
    }

    /// How many there are
    pub const fn count(mut self, count: u8) -> Self {
        self.count = count;
        self
    }

    /// The name, which is not italic unless the text says so
    pub fn name(mut self, name: impl Into<TextComponent>) -> Self {
        self.properties.name = Some(name.into());
        self
    }

    /// Adds lines below the name, which are not italic unless the text says so
    pub fn lore<T: Into<TextComponent>>(mut self, lines: impl IntoIterator<Item = T>) -> Self {
        let lines = lines.into_iter().map(Into::into);
        self.properties.lore.extend(lines);
        self
    }

    /// Adds an enchantment
    pub fn enchant(mut self, enchantment: Enchantment, level: u32) -> Self {
        let value = EnchantmentValue { enchantment, level };
        self.properties.enchantments.push(value);
        self
    }

    /// Adds an enchantment of a data pack or plugin by its name, such as `my_plugin:lifesteal`
    pub fn custom_enchant(mut self, enchantment: &str, level: u32) -> Self {
        let value = CustomEnchantmentValue {
            enchantment_id: enchantment.into(),
            level,
        };
        self.properties.custom_enchantments.push(value);
        self
    }

    /// Changes an attribute of whoever has the item in this slot, on top of what the item does
    /// without it
    pub fn attribute(
        mut self,
        attribute: Attribute,
        modifier: AttributeModifier,
        slot: AttributeModifierSlot,
    ) -> Self {
        let modifier = ItemAttributeModifier {
            attribute,
            modifier,
            slot,
        };
        self.properties.attribute_modifiers.push(modifier);
        self
    }

    /// Lets the item glow like an enchanted one, or stops an enchanted one from glowing
    pub fn glowing(self, is_glowing: bool) -> Self {
        self.component("enchantment_glint_override", is_glowing)
    }

    /// The model from a resource pack, such as `my_pack:fire_sword`
    pub fn model(self, model: &str) -> Self {
        self.component("item_model", model)
    }

    /// Never takes damage
    pub fn unbreakable(self) -> Self {
        self.component("unbreakable", NbtTree::compound([]))
    }

    /// Writes data onto the item that [`PersistentDataHolder`] reads
    pub fn data(mut self, namespace: &str, key: &str, value: impl Into<NbtTree>) -> Self {
        self.properties.custom_data.push(CustomDataValue {
            namespace: namespace.into(),
            key: key.into(),
            value: value.into(),
        });
        self
    }

    /// Leaves components out of the tooltip, such as [`DataComponent::Enchantments`] or
    /// [`DataComponent::AttributeModifiers`]
    pub fn hide(mut self, components: impl IntoIterator<Item = DataComponent>) -> Self {
        self.properties.hidden.extend(components);
        self
    }

    /// Shows no tooltip at all, which suits the items that fill up a menu
    pub fn hide_tooltip(self) -> Self {
        let value = NbtTree::compound([("hide_tooltip", true.into())]);
        self.component("tooltip_display", value)
    }

    /// Sets any other [component](https://minecraft.wiki/w/Data_component_format) in the format
    /// that commands and data packs use. One that cannot be read is left out, and the log says so
    pub fn component(mut self, name: &str, value: impl Into<NbtTree>) -> Self {
        self.properties.components.push(ComponentValue {
            name: name.into(),
            value: value.into(),
        });
        self
    }

    /// Runs what [`Context::on_item_use`](crate::Context::on_item_use) or
    /// [`Context::on_item_click`](crate::Context::on_item_click) registered for this name
    pub fn action(self, name: &str) -> Self {
        self.data(action::plugin_name(), action::ACTION, name)
    }

    /// Makes the item
    #[must_use]
    pub fn build(self) -> ItemStack {
        ItemStack::create(&self.key, self.count, self.properties)
    }
}

impl From<Item> for ItemStack {
    fn from(item: Item) -> Self {
        item.build()
    }
}
