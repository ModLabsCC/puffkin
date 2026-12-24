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
use soulshale_abi::events::{click, drag_type, event, menu_flag};
use soulshale_plugin_host::GameEvent;

use crate::{
    bridge::Bridge,
    game_events::Forward,
    inventories::{Container, menu},
    items,
};

/// The off hand's number among the hotbar keys.
const OFF_HAND_KEY: i64 = 40;

/// The step of a drag that ends it, and the bits of the packet's button that name it.
const DRAG_END: i8 = 2;
const DRAG_STEP_BITS: i8 = 3;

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
        let at = self
            .player
            .open_container_pos
            .load()
            .map(|pos| [pos.0.x, pos.0.y, pos.0.z]);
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
        bridge.fire(&self.player.world(), &mut fired);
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

/// What a drag of `cursor` over `slots` puts into them, and what stays on the cursor.
fn dragged(cursor: &ItemStack, slots: &[ItemStack], drag: u32) -> (Vec<ItemStack>, ItemStack) {
    let mut rest = cursor.clone();
    let results = slots
        .iter()
        .map(|slot| {
            let max = cursor.get_max_stack_size();
            let share = match drag {
                drag_type::SPLIT => {
                    cursor.item_count / u8::try_from(slots.len()).unwrap_or(u8::MAX).max(1)
                }
                drag_type::ONE_EACH => 1,
                _ => max,
            };
            let before = if slot.is_empty() { 0 } else { slot.item_count };
            let count = before.saturating_add(share).min(max);
            if drag != drag_type::CLONE {
                rest.decrement(count.saturating_sub(before));
            }
            cursor.copy_with_count(count)
        })
        .collect();
    (results, rest)
}

impl Forward for InventoryDragEvent {
    fn forward(&mut self, bridge: &Bridge) {
        if self.button & DRAG_STEP_BITS != DRAG_END {
            return;
        }
        let drag = u32::from((self.button >> 2).unsigned_abs());
        let (window, slots, stacks, cursor) = {
            let menu = menu(&self.player);
            let menu = menu.lock().unwrap_or_else(PoisonError::into_inner);
            let behaviour = menu.get_behaviour();
            let slots = behaviour.drag_slots.clone();
            let stacks: Vec<_> = slots
                .iter()
                .filter_map(|slot| behaviour.slots.get(*slot as usize))
                .map(|slot| slot.get_cloned_stack())
                .collect();
            let cursor = behaviour
                .cursor_stack
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            (menu.window_type(), slots, stacks, cursor)
        };
        if slots.is_empty() || slots.len() != stacks.len() || cursor.is_empty() {
            return;
        }
        let (mut results, rest) = dragged(&cursor, &stacks, drag);
        if !rest.is_empty() {
            results.push(rest);
        }
        let numbers: Vec<_> = slots.iter().map(u32::to_string).collect();
        let (slots, item, cursor) = (
            format!("[{}]", numbers.join(",")),
            items::list_text(&results),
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

#[cfg(test)]
mod tests {
    use puffkin_data::item::Item;

    use super::*;

    fn counts(cursor: u8, slots: &[u8], drag: u32) -> (Vec<u8>, u8) {
        let slots: Vec<_> = slots
            .iter()
            .map(|count| match count {
                0 => ItemStack::EMPTY.clone(),
                count => ItemStack::new(*count, &Item::STONE),
            })
            .collect();
        let (results, rest) = dragged(&ItemStack::new(cursor, &Item::STONE), &slots, drag);
        let rest = if rest.is_empty() { 0 } else { rest.item_count };
        (results.iter().map(|stack| stack.item_count).collect(), rest)
    }

    #[test]
    fn a_drag_shares_the_cursor_and_keeps_what_does_not_fit() {
        assert_eq!(counts(10, &[0, 0, 5], drag_type::SPLIT), (vec![3, 3, 8], 1));
        assert_eq!(counts(10, &[63, 0], drag_type::SPLIT), (vec![64, 5], 4));
        assert_eq!(counts(10, &[0, 7], drag_type::ONE_EACH), (vec![1, 8], 8));
        assert_eq!(counts(1, &[0, 7], drag_type::CLONE), (vec![64, 64], 1));
    }
}
