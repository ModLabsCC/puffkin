//! Plugin inventory and container management utilities.
//!
//! This module provides a unified API for inspecting, modifying, and interacting
//! with player inventories, ender chests, custom GUIs, and container block entities.
//!
//! # Examples
//!
//! ## Inspecting and Modifying a Player's Inventory
//! ```rust,ignore
//! use puffkin_plugin_api::{Player, ItemStack};
//!
//! async fn equip_player(player: &Player) {
//!     let inv = player.get_inventory();
//!     inv.set_helmet(Some(ItemStack::new("minecraft:diamond_helmet", 1))).await;
//!     inv.set_boots(Some(ItemStack::new("minecraft:diamond_boots", 1))).await;
//!
//!     let storage = inv.as_inventory();
//!     storage.set_item(0, Some(ItemStack::new("minecraft:diamond_sword", 1))).await;
//! }
//! ```
//!
//! ## Interacting with Custom GUIs
//! ```rust,ignore
//! use puffkin_plugin_api::gui::Gui;
//!
//! async fn setup_gui(gui: &Gui) {
//!     let inv = gui.get_inventory().await;
//!     inv.clear().await;
//! }
//! ```
//!
//! ## Deciding What Hoppers May Do
//! ```rust,ignore
//! use puffkin_plugin_api::{block_entity::FurnaceBlockEntity, Sides, SlotAccess, SlotRule};
//!
//! /// Hoppers above bring ore and coal, and nothing takes out the results.
//! fn guard(furnace: &FurnaceBlockEntity) -> Result<(), String> {
//!     let top = SlotAccess::through(Sides::TOP);
//!     let rules = [
//!         top.clone().only(["minecraft:raw_iron", "minecraft:raw_gold"]),
//!         top.only(["#minecraft:coals"]),
//!         SlotAccess::closed(),
//!     ];
//!     for (slot, insert) in (0..).zip(rules) {
//!         let extract = SlotAccess::closed();
//!         furnace.get_container().set_slot_rule(slot, Some(&SlotRule { insert, extract }))?;
//!     }
//!     Ok(())
//! }
//! ```

pub use crate::wit::puffkin::plugin::block_entity::{Sides, SlotAccess, SlotRule};
pub use crate::wit::puffkin::plugin::inventory::{Inventory, PlayerInventory};

impl Sides {
    /// All sides except the top and the bottom.
    #[must_use]
    pub fn around() -> Self {
        Self::NORTH | Self::SOUTH | Self::WEST | Self::EAST
    }
}

impl SlotAccess {
    /// Every item, through these sides.
    #[must_use]
    pub const fn through(sides: Sides) -> Self {
        Self { sides, items: None }
    }

    /// Nothing at all.
    #[must_use]
    pub fn closed() -> Self {
        Self::through(Sides::empty())
    }

    /// Only these items such as `minecraft:coal`, and those with these tags such as
    /// `#minecraft:coals`.
    #[must_use]
    pub fn only<I: Into<String>>(mut self, items: impl IntoIterator<Item = I>) -> Self {
        self.items = Some(items.into_iter().map(Into::into).collect());
        self
    }
}
