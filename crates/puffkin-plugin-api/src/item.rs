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

use crate::wit::puffkin::plugin::item_stack::ItemStack;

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
