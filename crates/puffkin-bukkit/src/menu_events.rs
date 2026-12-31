//! What players do in menus, as the plugins hear about it.

use std::sync::{PoisonError, atomic::Ordering};

use puffkin_core::{
    entity::player::Player,
    plugin::{
        inventory::{inventory_drag::InventoryDragEvent, inventory_open::InventoryOpenEvent},
        player::{inventory_close::InventoryCloseEvent, inventory_interact::InventoryClickEvent},
    },
};
use puffkin_data::{item_stack::ItemStack, screen::WindowType};
use puffkin_inventory::screen_handler::ClickType;
use soulshale_abi::events::{click, event, menu_flag};
use soulshale_plugin_host::GameEvent;

use crate::{
    bridge::Bridge,
    game_events::Forward,
    inventories::{Container, menu},
    items,
};

/// The off hand's number among the hotbar keys.
const OFF_HAND_KEY: i64 = 40;

const fn menu_type(window: Option<WindowType>) -> &'static str {
    let Some(window) = window else {
        return "minecraft:inventory";
    };
    match window {
        WindowType::Generic9x1 => "minecraft:generic_9x1",
        WindowType::Generic9x2 => "minecraft:generic_9x2",
        WindowType::Generic9x3 => "minecraft:generic_9x3",
        WindowType::Generic9x4 => "minecraft:generic_9x4",
        WindowType::Generic9x5 => "minecraft:generic_9x5",
        WindowType::Generic9x6 => "minecraft:generic_9x6",
        WindowType::Generic3x3 => "minecraft:generic_3x3",
        WindowType::Crafter3x3 => "minecraft:crafter_3x3",
        WindowType::Jukebox => "minecraft:jukebox",
        WindowType::Anvil => "minecraft:anvil",
        WindowType::Beacon => "minecraft:beacon",
        WindowType::BlastFurnace => "minecraft:blast_furnace",
        WindowType::BrewingStand => "minecraft:brewing_stand",
        WindowType::Crafting => "minecraft:crafting",
        WindowType::Enchantment => "minecraft:enchantment",
        WindowType::Furnace => "minecraft:furnace",
        WindowType::Grindstone => "minecraft:grindstone",
        WindowType::Hopper => "minecraft:hopper",
        WindowType::Lectern => "minecraft:lectern",
        WindowType::Loom => "minecraft:loom",
        WindowType::Merchant => "minecraft:merchant",
        WindowType::ShulkerBox => "minecraft:shulker_box",
        WindowType::Smithing => "minecraft:smithing",
        WindowType::Smoker => "minecraft:smoker",
        WindowType::CartographyTable => "minecraft:cartography_table",
        WindowType::Stonecutter => "minecraft:stonecutter",
    }
}

/// The open menu's number and whether a plugin made it.
fn open_menu(player: &Player) -> (u8, bool) {
    let menu = menu(player);
    let menu = menu.lock().unwrap_or_else(PoisonError::into_inner);
    let behaviour = menu.get_behaviour();
    let by_plugin = behaviour
        .slots
        .first()
        .is_some_and(|slot| slot.get_inventory().as_any().is::<Container>());
    (behaviour.sync_id, by_plugin)
}

impl Forward for InventoryOpenEvent {
    fn forward(&mut self, bridge: &Bridge) {
        let at = self.block_pos.map(|pos| [pos.0.x, pos.0.y, pos.0.z]);
        let mut fired = GameEvent {
            kind: event::INVENTORY_OPEN,
            cancelled: self.cancelled,
            entity: self.player.gameprofile.id.as_u128(),
            key: menu_type(self.window_type),
            value: self
                .player
                .screen_handler_sync_id
                .load(Ordering::Relaxed)
                .into(),
            pos: at.unwrap_or_default(),
            extra: at.is_some().into(),
            ..GameEvent::default()
        };
        bridge.fire(&self.world, &mut fired);
        self.cancelled = fired.cancelled;
    }
}

impl Forward for InventoryCloseEvent {
    fn forward(&mut self, bridge: &Bridge) {
        let (container, by_plugin) = open_menu(&self.player);
        let mut flags = 0;
        if by_plugin {
            flags |= menu_flag::PLUGIN;
        }
        if !bridge.game.closing.load(Ordering::Relaxed) {
            flags |= menu_flag::CLIENT;
        }
        let at = self.block_pos.map(|pos| [pos.0.x, pos.0.y, pos.0.z]);
        let mut fired = GameEvent {
            kind: event::INVENTORY_CLOSE,
            entity: self.player.gameprofile.id.as_u128(),
            key: menu_type(self.window_type),
            value: container.into(),
            pos: at.unwrap_or_default(),
            extra: at.is_some().into(),
            flags,
            ..GameEvent::default()
        };
        bridge.fire(&self.world, &mut fired);
    }
}

/// The kind of click and its button, numbered like in vanilla's packet.
fn click_of(click: ClickType) -> (u32, i64) {
    match click {
        ClickType::Left => (click::PICKUP, 0),
        ClickType::Right | ClickType::Unknown => (click::PICKUP, 1),
        ClickType::ShiftLeft => (click::QUICK_MOVE, 0),
        ClickType::ShiftRight => (click::QUICK_MOVE, 1),
        ClickType::Middle => (click::CLONE, 2),
        ClickType::Drop => (click::THROW, 0),
        ClickType::ControlDrop => (click::THROW, 1),
        ClickType::DoubleClick => (click::PICKUP_ALL, 0),
        ClickType::NumberKey(key @ 0..9) => (click::SWAP, key.into()),
        ClickType::NumberKey(_) => (click::SWAP, OFF_HAND_KEY),
    }
}

impl Forward for InventoryClickEvent {
    fn forward(&mut self, bridge: &Bridge) {
        // Bukkit has an event of its own for drags
        if self.is_drag_step {
            return;
        }
        let text = |stack: &Option<ItemStack>| stack.as_ref().map(items::text).unwrap_or_default();
        let (item, cursor) = (text(&self.clicked_item), text(&self.cursor));
        let (cause, button) = click_of(self.click_type);
        let mut fired = GameEvent {
            kind: event::INVENTORY_CLICK,
            cancelled: self.cancelled,
            entity: self.player.gameprofile.id.as_u128(),
            key: menu_type(self.window_type),
            value: self.raw_slot.into(),
            extra: button,
            cause,
            item: &item,
            other_item: &cursor,
            ..GameEvent::default()
        };
        bridge.fire(&self.player.world(), &mut fired);
        self.cancelled = fired.cancelled;
    }
}

impl Forward for InventoryDragEvent {
    fn forward(&mut self, bridge: &Bridge) {
        let Some(result) = &self.result else {
            return;
        };
        if result.slots.is_empty() {
            return;
        }
        let (window, cursor) = {
            let menu = menu(&self.player);
            let menu = menu.lock().unwrap_or_else(PoisonError::into_inner);
            let cursor = menu
                .get_behaviour()
                .cursor_stack
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            (menu.window_type(), cursor)
        };
        let (numbers, mut stacks): (Vec<_>, Vec<_>) = result
            .slots
            .iter()
            .map(|(slot, stack)| (slot.to_string(), stack.clone()))
            .unzip();
        if !result.cursor.is_empty() {
            stacks.push(result.cursor.clone());
        }
        let drag = u32::from((self.button >> 2 & 3).unsigned_abs());
        let (slots, item, cursor) = (
            format!("[{}]", numbers.join(",")),
            items::list_text(&stacks),
            items::text(&cursor),
        );
        let mut fired = GameEvent {
            kind: event::INVENTORY_DRAG,
            cancelled: self.cancelled,
            entity: self.player.gameprofile.id.as_u128(),
            key: menu_type(window),
            text: &slots,
            extra: drag.into(),
            item: &item,
            other_item: &cursor,
            ..GameEvent::default()
        };
        bridge.fire(&self.player.world(), &mut fired);
        self.cancelled = fired.cancelled;
    }
}
