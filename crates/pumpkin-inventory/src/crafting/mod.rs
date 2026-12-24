//! Crafting module.
//!
//! This module handles crafting mechanics including:
//! - [`CraftingInventory`] - Temporary inventory for crafting slots
//! - [`CraftingScreenHandler`] - Screen handler for crafting tables and inventory crafting
//! - [`recipes`] - Recipe matching and crafting result calculation
//! - [`recipe_property_set`] - Items that recipes accept in smithing, cooking and brewing slots

pub mod crafting_inventory;
pub mod crafting_screen_handler;
pub mod recipe_property_set;
pub mod recipe_provider;
pub mod recipes;
