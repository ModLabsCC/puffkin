//! Screen handler module.
//!
//! This module defines the core screen handler system for container UIs.
//! A screen handler manages the server-side state of a container interface,
//! handling slot layout, click processing, item transfer, and synchronization
//! with the client.
//!
//! # Core Components
//!
//! - [`ScreenHandler`] - The main trait for container screen handlers
//! - [`ScreenHandlerBehaviour`] - Shared state for all screen handlers
//! - [`InventoryPlayer`] - Interface for player interactions with containers
//! - [`ScreenProperty`] - Container UI properties (progress bars, etc.)
//!
//! # Screen Handler Lifecycle
//!
//! 1. Creation - Screen handler is created with slots and sync ID
//! 2. Opening - Player opens the container, sync handler attaches
//! 3. Interaction - Click packets are processed, items move between slots
//! 4. Closing - Container closes, cursor item is dropped/given to player
//!
//! # Slot Indexing
//!
//! Slots are indexed from 0 within each screen handler. Special values:
//! - `-1` - Cursor slot (held item)
//! - `-999` - Outside inventory (drop to world)

use crate::{
    container_click::MouseClick,
    player::player_inventory::PlayerInventory,
    slot::{NormalSlot, Slot},
    sync_handler::{SyncHandler, TrackedStack},
};
use crate::{
    inventory::{ComparableInventory, Inventory},
    window_property::PropertyDelegate,
};
use puffkin_data::item_stack::ItemStack;
use puffkin_data::{
    Enchantment,
    data_component_impl::{EquipmentSlot, EquipmentType, EquippableImpl},
    screen::WindowType,
    sound::Sound,
    statistic::StatisticCategory,
};
use puffkin_protocol::{
    codec::item_stack_seralizer::OptionalItemStackHash,
    java::{
        client::play::{
            CSetContainerContent, CSetContainerProperty, CSetContainerSlot, CSetCursorItem,
            CSetPlayerInventory, CSetSelectedSlot,
        },
        server::play::SlotActionType,
    },
};
use puffkin_util::{random::RandomSource, text::TextComponent};

/// Offhand slot of the player screen handler
pub const OFF_HAND_SCREEN_SLOT: i32 = 45;

/// Equipment slot behind a player screen handler slot (armor 5-8, offhand 45)
#[must_use]
pub const fn player_screen_equipment_slot(screen_slot: usize) -> Option<EquipmentSlot> {
    match screen_slot {
        5 => Some(EquipmentSlot::HEAD),
        6 => Some(EquipmentSlot::CHEST),
        7 => Some(EquipmentSlot::LEGS),
        8 => Some(EquipmentSlot::FEET),
        45 => Some(EquipmentSlot::OFF_HAND),
        _ => None,
    }
}
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::{any::Any, collections::HashMap, sync::Arc};
use tracing::warn;

/// Slot index indicating a click outside the inventory.
pub const SLOT_INDEX_OUTSIDE: i32 = -999;

/// The step of a drag that ends it, in the lower two bits of its button.
const DRAG_END: i32 = 2;

/// A tracked property for container UI elements.
///
/// Properties are used to synchronize UI state like furnace progress bars,
/// enchantment levels, and other visual indicators between server and client.
pub struct ScreenProperty {
    old_value: i32,
    index: u8,
    value: Arc<dyn PropertyDelegate>,
}

impl ScreenProperty {
    /// Creates a new screen property.
    ///
    /// # Arguments
    /// - `value` - The property delegate that holds the actual value
    /// - `index` - The property index for multi-value delegates
    pub fn new(value: Arc<dyn PropertyDelegate>, index: u8) -> Self {
        Self {
            old_value: value.get_property(i32::from(index)),
            index,
            value,
        }
    }

    /// Gets the current property value.
    #[must_use]
    pub fn get(&self) -> i32 {
        self.value.get_property(i32::from(self.index))
    }

    /// Sets the property value.
    pub fn set(&mut self, value: i32) {
        self.value.set_property(i32::from(self.index), value);
    }

    /// Checks if the value has changed since the last check.
    ///
    /// Updates the old value to the current value.
    pub fn has_changed(&mut self) -> bool {
        self.changed_value().is_some()
    }

    fn changed_value(&mut self) -> Option<i32> {
        let value = self.get();
        let previous = std::mem::replace(&mut self.old_value, value);
        (value != previous).then_some(value)
    }
}

/// Interface for player interactions with containers.
///
/// This trait abstracts the player's ability to:
/// - Drop items into the world
/// - Receive inventory packets
/// - Change equipment
/// - Receive experience
///
/// Implementors are typically player entities that can open containers.
pub trait InventoryPlayer: Send + Sync {
    fn as_any(&self) -> &dyn std::any::Any;

    /// The stack that the client shows instead of this one, if it is another one. `slot` is the
    /// window with its slot, or none for the cursor.
    fn shown_stack(&self, _slot: Option<(u8, usize)>, _stack: &ItemStack) -> Option<ItemStack> {
        None
    }

    /// Drops an item into the world.
    ///
    /// # Arguments
    /// - `item` - The item to drop
    /// - `retain_ownership` - If true, the player throws it away on purpose, so plugins can refuse it
    fn drop_item(&self, item: ItemStack, retain_ownership: bool);

    /// Gets the player's inventory.
    fn get_inventory(&self) -> Arc<PlayerInventory>;

    /// Checks if the player has infinite materials (creative mode).
    fn has_infinite_materials(&self) -> bool;

    /// Checks if the player is in creative mode.
    fn is_creative(&self) -> bool;

    /// Checks if the player is in spectator mode.
    fn is_spectator(&self) -> bool {
        false
    }

    /// Gets the player's experience level.
    fn experience_level(&self) -> i32;

    /// Adds or removes experience levels.
    fn add_experience_levels(&self, levels: i32);

    /// Gets the player's enchantment seed.
    fn enchantment_seed(&self) -> i32;

    /// Sets the player's enchantment seed.
    fn set_enchantment_seed(&self, seed: i32);

    /// Vanilla `player.random.nextInt()`.
    fn next_random_i32(&self) -> i32 {
        RandomSource::default().next_i32()
    }

    /// Vanilla `player.level().random`.
    fn level_random(&self) -> Arc<RandomSource> {
        Arc::default()
    }

    /// Sends a full container content packet.
    fn enqueue_inventory_packet(
        &self,
        packet: &CSetContainerContent,
        window_type: Option<WindowType>,
    );

    /// Sends a single slot update packet.
    fn enqueue_slot_packet(
        &self,
        packet: &CSetContainerSlot,
        window_type: Option<WindowType>,
        total_slots: usize,
    );

    /// Sends a cursor item update packet.
    fn enqueue_cursor_packet(&self, packet: &CSetCursorItem);

    /// Sends a property update packet.
    ///
    /// `properties` are the values of the whole window, because Bedrock combines some of them.
    fn enqueue_property_packet(
        &self,
        packet: &CSetContainerProperty,
        window_type: Option<WindowType>,
        properties: &[i32],
    );

    /// Sends the options of an enchanting table to clients that do not read them from properties.
    fn enqueue_enchant_options(
        &self,
        _level_requirements: &[i32; 3],
        _enchantment_ids: &[i32; 3],
        _enchantment_levels: &[i32; 3],
    ) {
    }

    /// Sends a player inventory slot update.
    fn enqueue_slot_set_packet(&self, packet: &CSetPlayerInventory);

    /// Sends a selected slot update.
    fn enqueue_set_held_item_packet(&self, packet: &CSetSelectedSlot);

    /// Sends an equipment change packet.
    fn enqueue_equipment_change(&self, slot: &EquipmentSlot, stack: &ItemStack);

    /// Spawns experience orbs at the player (used for furnace smelting).
    fn award_experience(&self, amount: i32);

    /// Increments a statistic for the player.
    fn increment_stat(&self, category: StatisticCategory, stat_id: i32, amount: i32);

    /// Plays a block sound at the open container position.
    fn play_block_sound(&self, sound: Sound, pitch: f32);

    /// Fires a prepare item enchant event. Returns true if cancelled.
    fn fire_prepare_item_enchant_event(
        &self,
        _item: &ItemStack,
        _level_requirements: &mut [i32; 3],
        _enchantment_id: &mut [i32; 3],
        _enchantment_level: &mut [i32; 3],
        _bookshelf_count: i32,
    ) -> bool {
        false
    }

    /// Fires an enchant item event. Returns true if cancelled.
    fn fire_enchant_item_event(
        &self,
        _item: &ItemStack,
        _option: i32,
        _exp_level_cost: i32,
        _enchantments_to_add: &mut Vec<(&'static Enchantment, i32)>,
    ) -> bool {
        false
    }

    /// Closes the player's current handled screen.
    fn close_screen_handler(&self) {}

    /// Performs anvil block damage and plays anvil sound events.
    fn use_anvil(&self) {}

    /// Performs grindstone experience drop and plays grindstone sound events.
    fn use_grindstone(&self, _xp_amount: i32) {}

    /// Called when the player successfully enchants an item in an enchanting table.
    fn on_enchanted_item(&self, _levels: i32) {}

    /// Called when the player takes a crafted item from a crafting result slot.
    fn on_recipe_crafted(&self, _item: &ItemStack) {}

    /// Like [`Self::on_recipe_crafted`], for menus that know which recipe was used.
    fn on_recipe_crafted_by_id(&self, _recipe_id: &str) {}

    /// Called when the player takes a brewed potion from a brewing stand potion slot.
    fn on_brewed_potion(&self) {}

    fn game_time(&self) -> i64 {
        0
    }

    fn sync_container_world_event(&self, _event: puffkin_data::world::WorldEvent) {}

    fn on_crafted_post_process(&self, _stack: &mut ItemStack) {}

    fn map_state(&self, _map_id: i32) -> Option<(bool, i8)> {
        None
    }
}

/// Gives a stack to the player or drops it if inventory is full.
///
/// Tries to insert the stack into the player's inventory first,
/// and drops it in the world if there's no room.
pub fn offer_or_drop_stack(player: &dyn InventoryPlayer, stack: ItemStack) {
    // TODO: Super weird disconnect logic in vanilla, investigate this later
    player.get_inventory().offer_or_drop_stack(stack, player);
}

/// The main trait for container screen handlers.
///
/// Screen handlers manage the server-side state of container UIs like chests,
/// furnaces, crafting tables, etc. They handle:
/// - Slot layout and management
/// - Click processing
/// - Item transfer logic (shift-click)
/// - Client synchronization
///
/// # Implementation
///
/// Implementors must provide:
/// - [`get_behaviour`](ScreenHandler::get_behaviour) and [`get_behaviour_mut`](ScreenHandler::get_behaviour_mut)
/// - [`quick_move`](ScreenHandler::quick_move) for shift-click behavior
/// - [`as_any`](ScreenHandler::as_any) for downcasting
// ScreenHandler.java
// TODO: Fully implement this
pub trait ScreenHandler: Send + Sync {
    // --- Synchronous Methods ---

    /// Gets the window type for this screen handler.
    fn window_type(&self) -> Option<WindowType> {
        self.get_behaviour().window_type
    }

    /// Returns this screen handler as an Any reference.
    fn as_any(&self) -> &dyn Any;

    /// Returns this screen handler as a mutable Any reference.
    fn as_any_mut(&mut self) -> &mut dyn Any;

    /// Gets the sync ID for this screen handler.
    fn sync_id(&self) -> u8 {
        self.get_behaviour().sync_id
    }

    /// Whether this is a menu of a plugin, where most items are buttons.
    fn is_menu(&self) -> bool {
        false
    }

    /// Checks if the player can use this container.
    fn can_use(&self, _player: &dyn InventoryPlayer) -> bool {
        true
    }

    /// Gets a reference to the screen handler behaviour.
    fn get_behaviour(&self) -> &ScreenHandlerBehaviour;

    /// Gets a mutable reference to the screen handler behaviour.
    fn get_behaviour_mut(&mut self) -> &mut ScreenHandlerBehaviour;

    /// Adds a slot to this screen handler.
    ///
    /// Assigns an ID and sets up tracking for the slot.
    fn add_slot(&mut self, slot: Arc<dyn Slot>) -> Arc<dyn Slot> {
        let behaviour = self.get_behaviour_mut();
        slot.set_id(behaviour.slots.len());
        behaviour.slots.push(slot.clone());
        behaviour.tracked_stacks.push(ItemStack::EMPTY.clone());
        behaviour.previous_tracked_stacks.push(TrackedStack::EMPTY);

        slot
    }

    /// Adds hotbar slots (0-8) from the player inventory.
    fn add_player_hotbar_slots(&mut self, player_inventory: &Arc<dyn Inventory>) {
        for i in 0..9 {
            self.add_slot(Arc::new(NormalSlot::new(player_inventory.clone(), i)));
        }
    }

    /// Adds main inventory slots (9-35) from the player inventory.
    fn add_player_inventory_slots(&mut self, player_inventory: &Arc<dyn Inventory>) {
        for i in 0..3 {
            for j in 0..9 {
                self.add_slot(Arc::new(NormalSlot::new(
                    player_inventory.clone(),
                    j + (i + 1) * 9,
                )));
            }
        }
    }

    /// Adds all player inventory slots (main + hotbar).
    fn add_player_slots(&mut self, player_inventory: &Arc<dyn Inventory>) {
        self.add_player_inventory_slots(player_inventory);
        self.add_player_hotbar_slots(player_inventory);
    }

    /// Records a received hash for a slot (for sync tracking).
    fn set_received_hash(&mut self, slot: usize, hash: OptionalItemStackHash) {
        let behaviour = self.get_behaviour_mut();
        if slot < behaviour.previous_tracked_stacks.len() {
            behaviour.previous_tracked_stacks[slot].set_received_hash(hash);
        } else {
            warn!(
                "Incorrect slot index: {} available slots: {}",
                slot,
                behaviour.previous_tracked_stacks.len()
            );
        }
    }

    /// Records a received stack for a slot (for sync tracking).
    fn set_received_stack(&mut self, slot: usize, stack: ItemStack) {
        let behaviour = self.get_behaviour_mut();
        behaviour.previous_tracked_stacks[slot].set_received_stack(stack);
    }

    /// Sends the stack in a slot with the next updates, whatever the client has there.
    fn forget_received_stack(&mut self, slot: usize) {
        let behaviour = self.get_behaviour_mut();
        behaviour.previous_tracked_stacks[slot] = TrackedStack::EMPTY;
    }

    /// Records a received cursor hash (for sync tracking).
    fn set_received_cursor_hash(&mut self, hash: OptionalItemStackHash) {
        let behaviour = self.get_behaviour_mut();
        behaviour.previous_cursor_stack.set_received_hash(hash);
    }

    /// Adds a property to track.
    fn add_property(&mut self, property: ScreenProperty) {
        let behaviour = self.get_behaviour_mut();
        behaviour.properties.push(property);
        behaviour.tracked_property_values.push(0);
    }

    /// Adds multiple properties to track.
    fn add_properties(&mut self, properties: Vec<ScreenProperty>) {
        for property in properties {
            self.add_property(property);
        }
    }

    /// Called when the container is closed by the player.
    ///
    /// Default implementation drops the cursor item.
    fn on_closed(&mut self, player: &dyn InventoryPlayer) {
        self.default_on_closed(player);
    }

    /// Default close behavior - drops the cursor item.
    fn default_on_closed(&mut self, player: &dyn InventoryPlayer) {
        let behaviour = self.get_behaviour_mut();

        let mut cursor_stack_lock = behaviour
            .cursor_stack
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);

        if !cursor_stack_lock.is_empty() {
            offer_or_drop_stack(player, cursor_stack_lock.clone());
            *cursor_stack_lock = ItemStack::EMPTY.clone();
        }
    }

    /// Drops all items from an inventory into the world.
    fn drop_inventory(&self, player: &dyn InventoryPlayer, inventory: Arc<dyn Inventory>) {
        for i in 0..inventory.size() {
            offer_or_drop_stack(player, inventory.remove_stack(i));
        }
    }

    /// Copies tracked slot state from another screen handler.
    ///
    /// Used when reopening a container to restore previous state.
    fn copy_shared_slots(&mut self, other: Arc<Mutex<dyn ScreenHandler>>) {
        let mut table: HashMap<ComparableInventory, HashMap<usize, usize>> = HashMap::new();
        let other_binding = other
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let other_behaviour = other_binding.get_behaviour();

        for (i, other_slot) in other_behaviour.slots.iter().enumerate() {
            let mut hash_map = HashMap::new();
            hash_map.insert(other_slot.get_index(), i);
            table.insert(
                ComparableInventory(other_slot.get_inventory().clone()),
                hash_map,
            );
        }

        for i in 0..self.get_behaviour().slots.len() {
            let slot = self.get_behaviour().slots[i].clone();
            let inventory = slot.get_inventory();
            let index = slot.get_index();

            if let Some(hash_map) = table.get(&ComparableInventory(inventory.clone()))
                && let Some(other_index) = hash_map.get(&index)
            {
                self.get_behaviour_mut().tracked_stacks[i] =
                    other_behaviour.tracked_stacks[*other_index].clone();
                self.get_behaviour_mut().previous_tracked_stacks[i] =
                    other_behaviour.previous_tracked_stacks[*other_index].clone();
            }
        }
    }

    /// Synchronizes the full state to the client.
    ///
    /// Captures current slot states and sends a full update packet.
    fn sync_state(&mut self) {
        let behaviour = self.get_behaviour_mut();
        let mut previous_tracked_stacks = Vec::new();

        for i in 0..behaviour.slots.len() {
            let stack = behaviour.slots[i].get_cloned_stack();
            previous_tracked_stacks.push(stack.clone());
            behaviour.previous_tracked_stacks[i].set_received_stack(stack);
        }

        let cursor_stack = behaviour
            .cursor_stack
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        behaviour
            .previous_cursor_stack
            .set_received_stack(cursor_stack.clone());

        for idx in 0..behaviour.properties.len() {
            if let Some(value) = self.get_behaviour_mut().properties[idx].changed_value() {
                self.update_tracked_properties(idx as i32, value);
            }
            let behaviour = self.get_behaviour_mut();
            behaviour.tracked_property_values[idx] = behaviour.properties[idx].old_value;
        }

        let behaviour = self.get_behaviour_mut();
        let next_revision = behaviour.next_revision();

        if let Some(sync_handler) = behaviour.sync_handler.as_ref() {
            sync_handler.update_state(
                behaviour,
                &previous_tracked_stacks,
                &cursor_stack,
                &behaviour.tracked_property_values,
                next_revision,
            );
        }
    }

    /// Adds a listener for slot and property changes.
    fn add_listener(&mut self, listener: Arc<dyn ScreenHandlerListener>) {
        self.get_behaviour_mut().listeners.push(listener);
        self.send_content_updates();
    }

    /// Attaches a sync handler and performs initial sync.
    fn update_sync_handler(&mut self, sync_handler: Arc<SyncHandler>) {
        let behaviour = self.get_behaviour_mut();
        behaviour.sync_handler = Some(sync_handler);
        self.sync_state();
    }

    /// Sends all updates to the client.
    ///
    /// Updates tracked slots and properties.
    fn update_to_client(&mut self) {
        for i in 0..self.get_behaviour().slots.len() {
            let behaviour = self.get_behaviour_mut();
            let slot = behaviour.slots[i].clone();
            let stack = slot.get_cloned_stack();
            self.update_tracked_slot(i, stack);
        }

        self.sync_state();
    }

    /// Notify listeners independently of the last value sent to the client.
    fn update_tracked_properties(&mut self, idx: i32, value: i32) {
        let behaviour = self.get_behaviour();
        for listener in &behaviour.listeners {
            listener.on_property_update(behaviour, idx as u8, value);
        }
    }

    fn check_property_updates(&mut self, idx: i32, value: i32) {
        let behaviour = self.get_behaviour_mut();
        if !behaviour.disable_sync
            && let Some(sync) = &behaviour.sync_handler
            && let Some(sent) = behaviour.tracked_property_values.get_mut(idx as usize)
            && *sent != value
        {
            *sent = value;
            sync.update_property(behaviour, idx, value);
        }
    }

    /// Updates the tracked state of a slot.
    fn update_tracked_slot(&mut self, slot: usize, stack: ItemStack) {
        let behaviour = self.get_behaviour_mut();
        let other_stack = &behaviour.tracked_stacks[slot];
        if !other_stack.are_equal(&stack) {
            behaviour.tracked_stacks[slot] = stack.clone();

            for listener in &behaviour.listeners {
                listener.on_slot_update(behaviour, slot as u8, stack.clone());
            }
        }
    }

    /// Checks if a slot needs to be synced to the client.
    fn check_slot_updates(&mut self, slot: usize, stack: ItemStack) {
        let behaviour = self.get_behaviour_mut();
        if !behaviour.disable_sync {
            let sync_handler = behaviour.sync_handler.as_ref();
            let place = Some((behaviour.sync_id, slot));
            let shown = |stack: &ItemStack| sync_handler?.shown_stack(place, stack);
            let prev_stack = &mut behaviour.previous_tracked_stacks[slot];

            if !prev_stack.is_in_sync(&stack, shown) {
                prev_stack.set_received_stack(stack.clone());
                let next_revision = behaviour.next_revision();
                if let Some(sync_handler) = behaviour.sync_handler.as_ref() {
                    sync_handler.update_slot(behaviour, slot, &stack, next_revision);
                }
            }
        }
    }

    /// Checks if the cursor stack needs to be synced.
    fn check_cursor_stack_updates(&mut self) {
        let behaviour = self.get_behaviour_mut();
        if !behaviour.disable_sync {
            let cursor_stack = behaviour
                .cursor_stack
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let sync_handler = behaviour.sync_handler.as_ref();
            let shown = |stack: &ItemStack| sync_handler?.shown_stack(None, stack);
            if !behaviour
                .previous_cursor_stack
                .is_in_sync(&cursor_stack, shown)
            {
                behaviour
                    .previous_cursor_stack
                    .set_received_stack(cursor_stack.clone());
                // The packet has no revision. A click from before it arrives has to count as
                // outdated, or the client keeps a stack on the cursor that it just put down.
                behaviour.next_revision();
                if let Some(sync_handler) = behaviour.sync_handler.as_ref() {
                    sync_handler.update_cursor_stack(&cursor_stack);
                }
            }
        }
    }

    /// Sends all content updates to listeners and sync handler.
    fn send_content_updates(&mut self) {
        let slots_len = self.get_behaviour().slots.len();

        for i in 0..slots_len {
            let slot = self.get_behaviour().slots[i].clone();
            let stack = slot.get_cloned_stack();

            self.update_tracked_slot(i, stack.clone());
            self.check_slot_updates(i, stack);
        }

        self.check_cursor_stack_updates();

        for idx in 0..self.get_behaviour().properties.len() {
            if let Some(value) = self.get_behaviour_mut().properties[idx].changed_value() {
                self.update_tracked_properties(idx as i32, value);
            }
            self.check_property_updates(idx as i32, self.get_behaviour().properties[idx].old_value);
        }
    }

    /// Checks if a slot index is valid.
    fn is_slot_valid(&self, slot: i32) -> bool {
        slot == -1 || slot == -999 || slot < self.get_behaviour().slots.len() as i32
    }

    /// Disables synchronization (for batch operations).
    fn disable_sync(&mut self) {
        let behaviour = self.get_behaviour_mut();
        behaviour.disable_sync = true;
    }

    /// Re-enables synchronization.
    fn enable_sync(&mut self) {
        let behaviour = self.get_behaviour_mut();
        behaviour.disable_sync = false;
    }

    /// Gets the screen handler slot index for an inventory slot.
    fn get_slot_index(&self, inventory: &Arc<dyn Inventory>, slot: usize) -> Option<usize> {
        (0..self.get_behaviour().slots.len()).find(|&i| {
            Arc::ptr_eq(&self.get_behaviour().slots[i].get_inventory(), inventory)
                && self.get_behaviour().slots[i].get_index() == slot
        })
    }

    /// Performs a quick move (shift-click) from a slot.
    ///
    /// Must be implemented by concrete screen handlers to define
    /// where items go when shift-clicked from specific slots.
    fn quick_move(&mut self, player: &dyn InventoryPlayer, slot_index: i32) -> ItemStack;

    /// Handles a button click event (e.g., enchantment selection, beacon effects).
    fn on_button_click(&mut self, _player: &dyn InventoryPlayer, _button_id: i32) -> bool {
        false
    }

    /// Inserts an item into a range of slots.
    ///
    /// First tries to stack with existing items, then fills empty slots.
    fn insert_item(
        &mut self,
        stack: &mut ItemStack,
        start_index: i32,
        end_index: i32,
        from_last: bool,
    ) -> bool {
        let mut success = false;
        let mut current_index = if from_last {
            end_index - 1
        } else {
            start_index
        };

        if stack.is_stackable() {
            while !stack.is_empty()
                && (if from_last {
                    current_index >= start_index
                } else {
                    current_index < end_index
                })
            {
                let slot = self.get_behaviour().slots[current_index as usize].clone();
                let mut slot_stack = slot.get_stack();

                if self.get_behaviour().can_put_in_slot(current_index as usize)
                    && !slot_stack.is_empty()
                    && slot_stack.are_items_and_components_equal(stack)
                {
                    let combined_count = slot_stack.item_count + stack.item_count;
                    let max_slot_count = slot.get_max_item_count_for_stack(&slot_stack);
                    if combined_count <= max_slot_count {
                        stack.set_count(0);
                        slot_stack.set_count(combined_count);
                        slot.set_stack(slot_stack);
                        success = true;
                    } else if slot_stack.item_count < max_slot_count {
                        stack.decrement(max_slot_count - slot_stack.item_count);
                        slot_stack.set_count(max_slot_count);
                        slot.set_stack(slot_stack);
                        success = true;
                    }
                }

                if from_last {
                    current_index -= 1;
                } else {
                    current_index += 1;
                }
            }
        }

        if !stack.is_empty() {
            if from_last {
                current_index = end_index - 1;
            } else {
                current_index = start_index;
            }

            while if from_last {
                current_index >= start_index
            } else {
                current_index < end_index
            } {
                let slot = self.get_behaviour().slots[current_index as usize].clone();
                let slot_stack = slot.get_stack();

                if self.get_behaviour().can_put_in_slot(current_index as usize)
                    && slot_stack.is_empty()
                    && slot.can_insert(stack)
                {
                    let max_count = slot.get_max_item_count_for_stack(stack);
                    slot.set_stack(stack.split(max_count.min(stack.item_count)));
                    slot.mark_dirty();
                    success = true;
                    break;
                }

                if from_last {
                    current_index -= 1;
                } else {
                    current_index += 1;
                }
            }
        }

        success
    }

    /// Toggles the selected item index on a bundle in `slot_index` (`AbstractContainerMenu.setSelectedBundleItemIndex`).
    fn set_selected_bundle_item_index(&mut self, slot_index: i32, selected_item_index: i32) {
        let Ok(slot_index) = usize::try_from(slot_index) else {
            return;
        };
        let slots = &self.get_behaviour().slots;
        if slot_index >= slots.len() {
            return;
        }
        let slot = slots[slot_index].clone();
        let mut stack = slot.get_stack();
        if stack
            .get_data_component::<puffkin_data::data_component_impl::BundleContentsImpl>()
            .is_none()
        {
            return;
        }
        if let Some(bundle) =
            stack.get_data_component_mut::<puffkin_data::data_component_impl::BundleContentsImpl>()
        {
            bundle.toggle_selected_item(selected_item_index);
            slot.get_inventory().set_stack(slot.get_index(), stack);
        }
    }

    /// Handles a slot click event.
    ///
    /// Override for custom click handling. Return true to prevent default handling.
    fn handle_slot_click(
        &self,
        _player: &dyn InventoryPlayer,
        _click_type: MouseClick,
        _slot: Arc<dyn Slot>,
        _slot_stack: ItemStack,
        _cursor_stack: ItemStack,
    ) -> bool {
        // TODO: required for bundle in the future
        false
    }

    /// Cancels any client-side changes and resynchronizes the state.
    fn cancel(&mut self) {
        self.sync_state();
    }

    /// Public entry point for slot click handling.
    fn on_slot_click(
        &mut self,
        slot_index: i32,
        button: i32,
        action_type: SlotActionType,
        player: &dyn InventoryPlayer,
    ) {
        self.internal_on_slot_click(slot_index, button, action_type, player);
    }

    /// Internal slot click handling implementation.
    ///
    /// Handles all click types: pickup, quick move, swap, throw, drag, clone.
    #[expect(clippy::too_many_lines)]
    fn internal_on_slot_click(
        &mut self,
        slot_index: i32,
        button: i32,
        action_type: SlotActionType,
        player: &dyn InventoryPlayer,
    ) {
        if action_type == SlotActionType::PickupAll {
            let behavior = self.get_behaviour();
            let Some(clicked) = usize::try_from(slot_index)
                .ok()
                .and_then(|index| behavior.slots.get(index))
            else {
                return;
            };
            let mut cursor_stack = behavior
                .cursor_stack
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if cursor_stack.is_empty()
                || !clicked.get_stack().is_empty() && clicked.can_take_items(player)
            {
                return;
            }

            let max_count = cursor_stack.get_max_stack_size();
            let slots_count = behavior.slots.len();
            // Full stacks are only taken when the others don't fill the cursor.
            for take_full_stacks in [false, true] {
                for index in 0..slots_count {
                    if cursor_stack.item_count >= max_count {
                        return;
                    }
                    let index = if button == 0 {
                        index
                    } else {
                        slots_count - 1 - index
                    };
                    let slot = &behavior.slots[index];
                    let stack = slot.get_stack();
                    if stack.is_empty()
                        || !can_quick_replace(&stack, &cursor_stack)
                        || !slot.can_take_items(player)
                        || !slot.can_take_for_pick_all()
                        || !behavior.can_grab_from_slot(index)
                        || !take_full_stacks && stack.item_count == max_count
                    {
                        continue;
                    }
                    let taken = slot.safe_take(
                        stack.item_count,
                        max_count - cursor_stack.item_count,
                        player,
                    );
                    cursor_stack.increment(taken.item_count);
                }
            }
        } else if action_type == SlotActionType::QuickCraft {
            let drag_type = button & 3;
            let drag_button = (button >> 2) & 3;
            let behaviour = self.get_behaviour_mut();
            if drag_type == 0 || !is_valid_drag_button(drag_button, player) {
                behaviour.drag_slots.clear();
            } else if drag_type == 1 {
                if slot_index < 0 {
                    warn!("Invalid slot index for drag action: {slot_index}. Must be >= 0");
                    return;
                }
                let cursor_stack = behaviour
                    .cursor_stack
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);

                let slot = &behaviour.slots[slot_index as usize];
                let stack = slot.get_stack();
                if behaviour.can_put_in_slot(slot_index as usize)
                    && !cursor_stack.is_empty()
                    && can_quick_replace(&stack, &cursor_stack)
                    && slot.can_insert(&cursor_stack)
                    && (drag_button == 2
                        || usize::from(cursor_stack.item_count) > behaviour.drag_slots.len())
                    && !behaviour.drag_slots.contains(&(slot_index as u32))
                {
                    behaviour.drag_slots.push(slot_index as u32);
                }
            } else if drag_type == DRAG_END {
                if behaviour.drag_slots.len() == 1 {
                    let slot = behaviour.drag_slots[0] as i32;
                    behaviour.drag_slots.clear();
                    self.internal_on_slot_click(slot, drag_button, SlotActionType::Pickup, player);

                    return;
                }

                if let Some(result) = behaviour.drag_result(button, player) {
                    for (index, stack) in result.slots {
                        behaviour.slots[index].set_stack(stack);
                    }
                    *behaviour
                        .cursor_stack
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner) = result.cursor;
                }
                behaviour.drag_slots.clear();
            }
        } else if action_type == SlotActionType::Throw {
            if slot_index >= 0
                && self.get_behaviour().can_grab_from_slot(slot_index as usize)
                && self
                    .get_behaviour()
                    .cursor_stack
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .is_empty()
            {
                let slot = self.get_behaviour().slots[slot_index as usize].clone();
                let prev_stack = slot.get_cloned_stack();
                if !prev_stack.is_empty() {
                    let amount = if button == 0 {
                        1
                    } else {
                        prev_stack.item_count
                    };
                    loop {
                        let taken = slot.safe_take(amount, u8::MAX, player);
                        if taken.is_empty() {
                            break;
                        }
                        let taken_item = taken.item;
                        player.drop_item(taken, true);
                        // A crafting result refills after each take, so throwing all keeps
                        // crafting until the result runs out or turns into another item.
                        if button != 1 || slot.get_cloned_stack().item != taken_item {
                            break;
                        }
                    }
                    if self.window_type().is_none() {
                        let remaining = slot.get_cloned_stack();
                        if (5..9).contains(&slot_index) && remaining.is_empty() {
                            let eq_slot = prev_stack
                                .get_data_component::<EquippableImpl>()
                                .map_or(&EquipmentSlot::MAIN_HAND, |e| e.slot);
                            player.enqueue_equipment_change(eq_slot, ItemStack::EMPTY);
                        } else if slot_index == OFF_HAND_SCREEN_SLOT {
                            player.enqueue_equipment_change(
                                &EquipmentSlot::OFF_HAND,
                                if remaining.is_empty() {
                                    ItemStack::EMPTY
                                } else {
                                    &remaining
                                },
                            );
                        }
                    }
                }
            }
        } else if action_type == SlotActionType::Clone {
            if player.has_infinite_materials() && slot_index >= 0 {
                let behaviour = self.get_behaviour_mut();
                let mut cursor_stack = behaviour
                    .cursor_stack
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if !cursor_stack.is_empty() {
                    return;
                }
                let slot = behaviour.slots[slot_index as usize].clone();
                let stack = slot.get_stack();
                *cursor_stack = stack.copy_with_count(stack.get_max_stack_size());
            }
        } else if (action_type == SlotActionType::Pickup
            || action_type == SlotActionType::QuickMove)
            && (button == 0 || button == 1)
        {
            let click_type = if button == 0 {
                MouseClick::Left
            } else {
                MouseClick::Right
            };

            // Drop item if outside inventory
            if slot_index == SLOT_INDEX_OUTSIDE {
                let mut cursor_stack = self
                    .get_behaviour()
                    .cursor_stack
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if !cursor_stack.is_empty() {
                    if click_type == MouseClick::Left {
                        player.drop_item(cursor_stack.clone(), true);
                        *cursor_stack = ItemStack::EMPTY.clone();
                    } else {
                        player.drop_item(cursor_stack.split(1), true);
                    }
                }
            } else if action_type == SlotActionType::QuickMove {
                if slot_index < 0 {
                    return;
                }

                let slot = self.get_behaviour().slots[slot_index as usize].clone();

                if !self.get_behaviour().can_grab_from_slot(slot_index as usize)
                    || !slot.can_take_items(player)
                {
                    return;
                }

                let mut moved_stack = self.quick_move(player, slot_index);

                while !moved_stack.is_empty()
                    && ItemStack::are_items_and_components_equal(
                        &slot.get_cloned_stack(),
                        &moved_stack,
                    )
                {
                    moved_stack = self.quick_move(player, slot_index);
                }
            } else {
                // Pickup
                if slot_index < 0 {
                    return;
                }

                let slot = self.get_behaviour().slots[slot_index as usize].clone();

                if click_type == MouseClick::Left {
                    slot.on_click(player);
                }

                let slot_stack = slot.get_cloned_stack();
                let can_put = self.get_behaviour().can_put_in_slot(slot_index as usize);
                let can_grab = self.get_behaviour().can_grab_from_slot(slot_index as usize);
                let mut cursor_stack = self
                    .get_behaviour()
                    .cursor_stack
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);

                // 26.3 Bundle click overrides (`AbstractContainerMenu.tryItemClickBehaviourOverride`):
                // 1. `BundleItem.overrideStackedOnOther` (bundle on cursor)
                if cursor_stack
                    .get_data_component::<puffkin_data::data_component_impl::BundleContentsImpl>()
                    .is_some()
                {
                    if click_type == MouseClick::Left && !slot_stack.is_empty() {
                        if can_grab
                            && slot.can_take_items(player)
                            && puffkin_data::data_component_impl::BundleContentsImpl::can_item_be_in_bundle(&slot_stack)
                        {
                            let max_to_add = cursor_stack
                                .get_data_component::<puffkin_data::data_component_impl::BundleContentsImpl>()
                                .map_or(0, |b| b.max_amount_to_add(&slot_stack));
                            if max_to_add > 0 {
                                let mut taken =
                                    slot.safe_take(slot_stack.item_count, max_to_add, player);
                                if !taken.is_empty()
                                    && let Some(bundle) = cursor_stack.get_data_component_mut::<puffkin_data::data_component_impl::BundleContentsImpl>()
                                    && bundle.try_insert(&mut taken)
                                {
                                    // The pitch of `BundleItem.playInsertSound`.
                                    player.level_random().skip(1);
                                }
                            }
                        }
                        slot.mark_dirty();
                        return;
                    } else if click_type == MouseClick::Right && slot_stack.is_empty() {
                        if can_put
                            && let Some(bundle) = cursor_stack.get_data_component_mut::<puffkin_data::data_component_impl::BundleContentsImpl>()
                            && let Some(extracted) = bundle.try_extract()
                        {
                            let mut remainder = if slot.can_insert(&extracted) {
                                slot.insert_stack(extracted)
                            } else {
                                extracted
                            };
                            if remainder.is_empty() {
                                // The pitch of `BundleItem.playRemoveOneSound`.
                                player.level_random().skip(1);
                            } else {
                                bundle.try_insert(&mut remainder);
                            }
                        }
                        slot.mark_dirty();
                        return;
                    }
                }

                // 2. `BundleItem.overrideOtherStackedOnMe` (bundle in slot)
                if slot_stack
                    .get_data_component::<puffkin_data::data_component_impl::BundleContentsImpl>()
                    .is_some()
                {
                    if click_type == MouseClick::Left && cursor_stack.is_empty() {
                        if slot_stack
                            .get_data_component::<puffkin_data::data_component_impl::BundleContentsImpl>()
                            .is_some_and(|b| {
                                b.selected_item
                                    != puffkin_data::data_component_impl::BundleContentsImpl::NO_SELECTED_ITEM_INDEX
                            })
                        {
                            let mut inner_slot_stack = slot.get_stack();
                            if let Some(bundle) = inner_slot_stack.get_data_component_mut::<puffkin_data::data_component_impl::BundleContentsImpl>() {
                                bundle.toggle_selected_item(
                                    puffkin_data::data_component_impl::BundleContentsImpl::NO_SELECTED_ITEM_INDEX,
                                );
                                slot.get_inventory()
                                    .set_stack(slot.get_index(), inner_slot_stack);
                            }
                        }
                    } else if click_type == MouseClick::Left && !cursor_stack.is_empty() {
                        if can_put
                            && slot.allow_modification(player)
                            && slot.can_insert(&cursor_stack)
                        {
                            let mut inner_slot_stack = slot.get_stack();
                            if let Some(bundle) = inner_slot_stack.get_data_component_mut::<puffkin_data::data_component_impl::BundleContentsImpl>()
                                && bundle.try_insert(&mut cursor_stack)
                            {
                                // The pitch of `BundleItem.playInsertSound`.
                                player.level_random().skip(1);
                                if cursor_stack.item_count == 0 {
                                    *cursor_stack = ItemStack::EMPTY.clone();
                                }
                                slot.set_stack(inner_slot_stack);
                            }
                        }
                        slot.mark_dirty();
                        return;
                    } else if click_type == MouseClick::Right && cursor_stack.is_empty() {
                        if can_grab && slot.allow_modification(player) {
                            let mut inner_slot_stack = slot.get_stack();
                            if let Some(bundle) = inner_slot_stack.get_data_component_mut::<puffkin_data::data_component_impl::BundleContentsImpl>()
                                && let Some(extracted) = bundle.try_extract()
                            {
                                // The pitch of `BundleItem.playRemoveOneSound`.
                                player.level_random().skip(1);
                                *cursor_stack = extracted;
                                slot.set_stack(inner_slot_stack);
                            }
                        }
                        slot.mark_dirty();
                        return;
                    } else if slot_stack
                        .get_data_component::<puffkin_data::data_component_impl::BundleContentsImpl>()
                        .is_some_and(|b| {
                            b.selected_item
                                != puffkin_data::data_component_impl::BundleContentsImpl::NO_SELECTED_ITEM_INDEX
                        })
                    {
                        let mut inner_slot_stack = slot.get_stack();
                        if let Some(bundle) = inner_slot_stack.get_data_component_mut::<puffkin_data::data_component_impl::BundleContentsImpl>() {
                            bundle.toggle_selected_item(
                                puffkin_data::data_component_impl::BundleContentsImpl::NO_SELECTED_ITEM_INDEX,
                            );
                            slot.get_inventory()
                                .set_stack(slot.get_index(), inner_slot_stack);
                        }
                    }
                }

                let equipment_slot = cursor_stack
                    .get_data_component::<EquippableImpl>()
                    .map_or(&EquipmentSlot::MAIN_HAND, |equippable| equippable.slot);

                if self.handle_slot_click(
                    player,
                    click_type.clone(),
                    slot.clone(),
                    slot_stack.clone(),
                    cursor_stack.clone(),
                ) {
                    return;
                }

                if slot_stack.is_empty() {
                    if can_put && !cursor_stack.is_empty() {
                        if self.window_type().is_none()
                            && equipment_slot.slot_type() == EquipmentType::HumanoidArmor
                            && (5..9).contains(&slot_index)
                            && slot.can_insert(&cursor_stack)
                        {
                            let equipped = cursor_stack.copy_with_count(1);
                            player.enqueue_equipment_change(equipment_slot, &equipped);
                        } else if self.window_type().is_none() && slot_index == OFF_HAND_SCREEN_SLOT
                        {
                            let transfer_count = if click_type == MouseClick::Left {
                                cursor_stack.item_count
                            } else {
                                1
                            };
                            let equipped = cursor_stack.copy_with_count(transfer_count);
                            player.enqueue_equipment_change(&EquipmentSlot::OFF_HAND, &equipped);
                        }

                        let transfer_count = if click_type == MouseClick::Left {
                            cursor_stack.item_count
                        } else {
                            1
                        };
                        *cursor_stack =
                            slot.insert_stack_count(cursor_stack.clone(), transfer_count);
                    }
                } else if slot.can_take_items(player) {
                    if cursor_stack.is_empty() && can_grab {
                        let take_count = if click_type == MouseClick::Left {
                            slot_stack.item_count
                        } else {
                            slot_stack.item_count.div_ceil(2)
                        };
                        let taken = slot.try_take_stack_range(take_count, u8::MAX, player);
                        if let Some(taken) = taken {
                            // Reverse order of operations, shouldn't affect anything
                            *cursor_stack = taken.clone();
                            slot.on_take_item(player, &taken);

                            if self.window_type().is_none() && (5..9).contains(&slot_index) {
                                let equipment_slot = cursor_stack
                                    .get_data_component::<EquippableImpl>()
                                    .map_or(&EquipmentSlot::MAIN_HAND, |equippable| {
                                        equippable.slot
                                    });
                                player.enqueue_equipment_change(equipment_slot, ItemStack::EMPTY);
                            } else if self.window_type().is_none()
                                && slot_index == OFF_HAND_SCREEN_SLOT
                            {
                                // A right click leaves half the stack in the offhand
                                let remaining = slot.get_cloned_stack();
                                player.enqueue_equipment_change(
                                    &EquipmentSlot::OFF_HAND,
                                    if remaining.is_empty() {
                                        ItemStack::EMPTY
                                    } else {
                                        &remaining
                                    },
                                );
                            }
                        }
                    } else if can_put && slot.can_insert(&cursor_stack) {
                        let matching_stack =
                            ItemStack::are_items_and_components_equal(&slot_stack, &cursor_stack);
                        if !matching_stack && !can_grab {
                            return;
                        }
                        if self.window_type().is_none()
                            && equipment_slot.slot_type() == EquipmentType::HumanoidArmor
                            && (5..9).contains(&slot_index)
                        {
                            player.enqueue_equipment_change(equipment_slot, &cursor_stack);
                        } else if self.window_type().is_none() && slot_index == OFF_HAND_SCREEN_SLOT
                        {
                            player
                                .enqueue_equipment_change(&EquipmentSlot::OFF_HAND, &cursor_stack);
                        }

                        if matching_stack {
                            let insert_count = if click_type == MouseClick::Left {
                                cursor_stack.item_count
                            } else {
                                1
                            };
                            *cursor_stack =
                                slot.insert_stack_count(cursor_stack.clone(), insert_count);
                        } else if cursor_stack.item_count
                            <= slot.get_max_item_count_for_stack(&cursor_stack)
                        {
                            let old_cursor_stack = cursor_stack.clone();
                            *cursor_stack = slot_stack;
                            slot.set_stack(old_cursor_stack);
                        }
                    } else if can_grab
                        && ItemStack::are_items_and_components_equal(&slot_stack, &cursor_stack)
                    {
                        let taken = slot.try_take_stack_range(
                            slot_stack.item_count,
                            cursor_stack
                                .get_max_stack_size()
                                .saturating_sub(cursor_stack.item_count),
                            player,
                        );

                        if let Some(taken) = taken {
                            cursor_stack.increment(taken.item_count);
                            slot.on_take_item(player, &taken);
                        }
                    }
                }

                slot.mark_dirty();
            }
        } else if action_type == SlotActionType::Swap && ((0..9).contains(&button) || button == 40)
        {
            if slot_index < 0 {
                return;
            }
            let player_inventory = player.get_inventory();
            let mut button_stack = player_inventory.get_stack(button as usize);
            let source_slot = self.get_behaviour().slots[slot_index as usize].clone();
            let source_stack = source_slot.get_cloned_stack();
            let can_put = self.get_behaviour().can_put_in_slot(slot_index as usize);
            let can_grab = self.get_behaviour().can_grab_from_slot(slot_index as usize);

            if !button_stack.is_empty() || !source_stack.is_empty() {
                if button_stack.is_empty() {
                    if can_grab && source_slot.can_take_items(player) {
                        player_inventory.set_stack(button as usize, source_stack.clone());
                        source_slot.set_stack(ItemStack::EMPTY.clone());
                        source_slot.on_take_item(player, &source_stack);
                    }
                } else if can_put
                    && source_stack.is_empty()
                    && source_slot.can_insert(&button_stack)
                {
                    let max_count = source_slot.get_max_item_count_for_stack(&button_stack);
                    if button_stack.item_count > max_count {
                        source_slot.set_stack(button_stack.split(max_count));
                        player_inventory.set_stack(button as usize, button_stack);
                    } else {
                        player_inventory.set_stack(button as usize, ItemStack::EMPTY.clone());
                        source_slot.set_stack(button_stack);
                    }
                } else if can_grab
                    && can_put
                    && source_slot.can_take_items(player)
                    && source_slot.can_insert(&button_stack)
                {
                    let max_count = source_slot.get_max_item_count_for_stack(&button_stack);
                    if button_stack.item_count > max_count {
                        source_slot.set_stack(button_stack.split(max_count));
                        player_inventory.set_stack(button as usize, button_stack);
                        source_slot.on_take_item(player, &source_stack);

                        let mut displaced_stack = source_stack;
                        player_inventory.insert_stack_anywhere(&mut displaced_stack);
                        if !displaced_stack.is_empty() {
                            player.drop_item(displaced_stack, true);
                        }
                    } else {
                        player_inventory.set_stack(button as usize, source_stack.clone());
                        source_slot.set_stack(button_stack);
                        source_slot.on_take_item(player, &source_stack);
                    }
                }
            }
        }
    }
}

/// Vanilla `AbstractContainerMenu.isValidQuickcraftType`: 2 is the middle button of creative players.
fn is_valid_drag_button(drag_button: i32, player: &dyn InventoryPlayer) -> bool {
    drag_button < 2 || drag_button == 2 && player.has_infinite_materials()
}

/// Vanilla `AbstractContainerMenu.canItemQuickReplace`, ignoring how many items are carried.
fn can_quick_replace(stack: &ItemStack, carried: &ItemStack) -> bool {
    stack.is_empty()
        || stack.are_items_and_components_equal(carried)
            && stack.item_count <= carried.get_max_stack_size()
}

pub trait ScreenHandlerListener: Send + Sync {
    fn on_slot_update(
        &self,
        _screen_handler: &ScreenHandlerBehaviour,
        _slot: u8,
        _stack: ItemStack,
    ) {
    }
    fn on_property_update(
        &self,
        _screen_handler: &ScreenHandlerBehaviour,
        _property: u8,
        _value: i32,
    ) {
    }
}

pub type SharedScreenHandler = Arc<Mutex<dyn ScreenHandler>>;

pub trait ScreenHandlerFactory: Send + Sync {
    fn create_screen_handler(
        &self,
        sync_id: u8,
        player_inventory: &Arc<PlayerInventory>,
        player: &dyn InventoryPlayer,
    ) -> Option<SharedScreenHandler>;
    fn get_display_name(&self) -> TextComponent;
}

pub struct ScreenHandlerBehaviour {
    /// Slots in this screen handler (includes both container and player slots).
    pub slots: Vec<Arc<dyn Slot>>,
    /// Sync ID for client-server matching (matches the window ID in protocol).
    pub sync_id: u8,
    /// Registered listeners for slot/property changes.
    pub listeners: Vec<Arc<dyn ScreenHandlerListener>>,
    /// Sync handler for sending updates to the client.
    pub sync_handler: Option<Arc<SyncHandler>>,
    /// Current tracked stacks for comparison with previous state.
    //TODO: Check if this is needed
    pub tracked_stacks: Vec<ItemStack>,
    /// The item currently held by the player's cursor (held item).
    pub cursor_stack: Arc<Mutex<ItemStack>>,
    /// Previous tracked stacks for detecting changes that need syncing.
    pub previous_tracked_stacks: Vec<TrackedStack>,
    /// Previous cursor stack for detecting cursor changes.
    pub previous_cursor_stack: TrackedStack,
    /// Revision counter for sync tracking (increments on each change).
    pub revision: AtomicU32,
    /// Whether sync is temporarily disabled (for batch operations).
    pub disable_sync: bool,
    /// Container properties (furnace progress, enchantment levels, etc.).
    pub properties: Vec<ScreenProperty>,
    /// Tracked property values for detecting changes.
    pub tracked_property_values: Vec<i32>,
    /// The window type for this container ( determines client UI).
    pub window_type: Option<WindowType>,
    /// Slots selected during a drag operation (for multi-slot distribution).
    pub drag_slots: Vec<u32>,
    /// Whether players can grab items out of the inventory.
    pub allow_grab_items: bool,
    /// Whether players can put items into the inventory from their own.
    pub allow_put_items: bool,
    /// Container slots that players may use even if the two settings above don't allow it.
    pub free_slots: Vec<usize>,
    /// Number of slots that belong to the container (not the player inventory).
    pub container_slots: usize,
}

/// What a drag does when it ends.
#[derive(Clone)]
pub struct DragResult {
    /// The slots that get something, with everything that is in them afterwards.
    pub slots: Vec<(usize, ItemStack)>,
    /// What stays on the cursor.
    pub cursor: ItemStack,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClickType {
    Left,
    Right,
    ShiftLeft,
    ShiftRight,
    Middle,
    Drop,
    ControlDrop,
    DoubleClick,
    NumberKey(u8),
    Unknown,
}

impl ScreenHandlerBehaviour {
    #[must_use]
    pub fn new(sync_id: u8, window_type: Option<WindowType>) -> Self {
        Self {
            slots: Vec::new(),
            sync_id,
            listeners: Vec::new(),
            sync_handler: None,
            tracked_stacks: Vec::new(),
            cursor_stack: Arc::new(Mutex::new(ItemStack::EMPTY.clone())),
            previous_tracked_stacks: Vec::new(),
            previous_cursor_stack: TrackedStack::EMPTY,
            revision: AtomicU32::new(0),
            disable_sync: false,
            properties: Vec::new(),
            tracked_property_values: Vec::new(),
            window_type,
            drag_slots: Vec::new(),
            allow_grab_items: true,
            allow_put_items: true,
            free_slots: Vec::new(),
            container_slots: 0,
        }
    }

    /// What a drag step with this button does to the slots and the cursor. `None` if it leaves them
    /// alone, like every step but the last one.
    ///
    /// A drag over a single slot becomes a click with the same result, except for a right click
    /// with a bundle.
    #[must_use]
    pub fn drag_result(&self, button: i32, player: &dyn InventoryPlayer) -> Option<DragResult> {
        let drag_button = (button >> 2) & 3;
        let slots_count = self.drag_slots.len();
        if button & 3 != DRAG_END
            || slots_count == 0
            || slots_count == 1 && drag_button == 2
            || !is_valid_drag_button(drag_button, player)
        {
            return None;
        }
        let cursor_stack = self
            .cursor_stack
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let source_max = cursor_stack.get_max_stack_size();
        let place_count = match drag_button {
            0 => usize::from(cursor_stack.item_count) / slots_count,
            1 => 1,
            _ => usize::from(source_max),
        };
        let mut remaining = i32::from(cursor_stack.item_count);
        let mut slots = Vec::with_capacity(slots_count);
        for &slot_index in &self.drag_slots {
            let slot_index = slot_index as usize;
            let Some(slot) = self.slots.get(slot_index) else {
                continue;
            };
            let stack = slot.get_stack();
            if can_quick_replace(&stack, &cursor_stack)
                && slot.can_insert(&cursor_stack)
                && (drag_button == 2 || usize::from(cursor_stack.item_count) >= slots_count)
                && self.can_put_in_slot(slot_index)
            {
                // An oversized stack in the slot is cut to the limit, the cursor gets the rest.
                let max = source_max.min(slot.get_max_item_count_for_stack(&cursor_stack));
                let count =
                    (place_count + usize::from(stack.item_count)).min(usize::from(max)) as u8;
                remaining -= i32::from(count) - i32::from(stack.item_count);
                slots.push((slot_index, cursor_stack.copy_with_count(count)));
            }
        }
        let cursor = if remaining > 0 {
            cursor_stack.copy_with_count(remaining.min(i32::from(u8::MAX)) as u8)
        } else {
            ItemStack::EMPTY.clone()
        };
        Some(DragResult { slots, cursor })
    }

    fn can_put_in_slot(&self, index: usize) -> bool {
        index >= self.container_slots || self.allow_put_items || self.free_slots.contains(&index)
    }

    #[must_use]
    pub fn can_grab_from_slot(&self, index: usize) -> bool {
        index >= self.container_slots || self.allow_grab_items || self.free_slots.contains(&index)
    }

    /// Lets the client get the stacks again that `is_outdated`, although they are still the same.
    pub fn send_again(&mut self, is_outdated: impl Fn(ItemStack) -> bool) {
        for (sent, slot) in self.previous_tracked_stacks.iter_mut().zip(&self.slots) {
            if is_outdated(slot.get_cloned_stack()) {
                *sent = TrackedStack::EMPTY;
            }
        }
        let cursor = self
            .cursor_stack
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if is_outdated(cursor.clone()) {
            self.previous_cursor_stack = TrackedStack::EMPTY;
        }
    }

    pub fn next_revision(&self) -> u32 {
        self.revision.fetch_add(1, Ordering::Relaxed);
        self.revision.fetch_and(32767, Ordering::Relaxed) & 32767
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity_equipment::EntityEquipment;
    use puffkin_data::item::Item;
    use puffkin_util::published_mutex::PublishedMutex;
    use std::sync::atomic::AtomicI32;

    #[test]
    fn shared_property_tracks_the_value_published_to_the_viewer() {
        use crate::lectern_screen_handler::{LecternController, LecternScreenHandler};

        struct Page(AtomicI32);
        impl LecternController for Page {
            fn current_page(&self) -> i32 {
                self.0.load(Ordering::Relaxed)
            }
            fn set_page(&self, page: i32) {
                self.0.store(page, Ordering::Relaxed);
            }
            fn on_book_taken(&self) {}
        }

        let page = Arc::new(Page(AtomicI32::new(0)));
        let mut menu =
            LecternScreenHandler::new(1, Arc::new(crate::SimpleInventory::new(1)), page.clone());
        menu.update_sync_handler(Arc::new(SyncHandler::new()));
        menu.disable_sync();
        page.set_page(1);
        menu.send_content_updates();
        assert_eq!(menu.get_behaviour().tracked_property_values, [0]);
        menu.enable_sync();
        menu.send_content_updates();
        assert_eq!(menu.get_behaviour().tracked_property_values, [1]);
    }

    struct TestPlayer(Arc<PlayerInventory>);

    impl TestPlayer {
        fn new() -> Self {
            Self(Arc::new(PlayerInventory::new(
                Arc::new(PublishedMutex::new(EntityEquipment::new())),
                Arc::new(rustc_hash::FxHashMap::default()),
            )))
        }
    }

    impl InventoryPlayer for TestPlayer {
        fn as_any(&self) -> &dyn Any {
            self
        }
        fn drop_item(&self, _item: ItemStack, _retain_ownership: bool) {}
        fn get_inventory(&self) -> Arc<PlayerInventory> {
            self.0.clone()
        }
        fn has_infinite_materials(&self) -> bool {
            false
        }
        fn is_creative(&self) -> bool {
            false
        }
        fn experience_level(&self) -> i32 {
            0
        }
        fn add_experience_levels(&self, _levels: i32) {}
        fn enchantment_seed(&self) -> i32 {
            0
        }
        fn set_enchantment_seed(&self, _seed: i32) {}
        fn enqueue_inventory_packet(
            &self,
            _packet: &CSetContainerContent,
            _window_type: Option<WindowType>,
        ) {
        }
        fn enqueue_slot_packet(
            &self,
            _packet: &CSetContainerSlot,
            _window_type: Option<WindowType>,
            _total_slots: usize,
        ) {
        }
        fn enqueue_cursor_packet(&self, _packet: &CSetCursorItem) {}
        fn enqueue_property_packet(
            &self,
            _packet: &CSetContainerProperty,
            _window_type: Option<WindowType>,
            _properties: &[i32],
        ) {
        }
        fn enqueue_slot_set_packet(&self, _packet: &CSetPlayerInventory) {}
        fn enqueue_set_held_item_packet(&self, _packet: &CSetSelectedSlot) {}
        fn enqueue_equipment_change(&self, _slot: &EquipmentSlot, _stack: &ItemStack) {}
        fn award_experience(&self, _amount: i32) {}
        fn increment_stat(&self, _category: StatisticCategory, _stat_id: i32, _amount: i32) {}
        fn play_block_sound(&self, _sound: Sound, _pitch: f32) {}
    }

    /// A chest menu with `slots` in its first slots and `cursor` on the cursor.
    fn chest_menu(
        slots: &[ItemStack],
        cursor: ItemStack,
    ) -> (
        crate::generic_container_screen_handler::GenericContainerScreenHandler,
        Arc<crate::SimpleInventory>,
        TestPlayer,
    ) {
        let player = TestPlayer::new();
        let chest = Arc::new(crate::SimpleInventory::new(27));
        for (index, stack) in slots.iter().enumerate() {
            chest.set_stack(index, stack.clone());
        }
        let menu = crate::generic_container_screen_handler::create_generic_9x3(
            1,
            &player.0,
            chest.clone(),
            &player,
        );
        *menu.get_behaviour().cursor_stack.lock().unwrap() = cursor;
        (menu, chest, player)
    }

    /// `/item` and loot tables can make stacks above the limit of an item.
    #[test]
    fn dragging_over_a_stack_above_its_limit_leaves_the_stack() {
        let swords = ItemStack::new(3, &Item::IRON_SWORD);
        let (mut menu, chest, player) = chest_menu(std::slice::from_ref(&swords), swords.clone());
        for (slot, button) in [(-999, 0), (0, 1), (1, 1), (2, 1), (-999, 2)] {
            menu.on_slot_click(slot, button, SlotActionType::QuickCraft, &player);
        }
        let counts: Vec<_> = (0..4)
            .map(|slot| chest.get_stack(slot).item_count)
            .collect();
        assert_eq!(counts, [3, 1, 1, 0]);
        let cursor = menu.get_behaviour().cursor_stack.lock().unwrap().item_count;
        assert_eq!(cursor, 1);
    }

    #[test]
    fn a_drag_shares_the_cursor_and_keeps_what_does_not_fit() {
        const LEFT: i32 = 0;
        const RIGHT: i32 = 1;
        let dragged = |cursor: u8, before: &[u8], button: i32| {
            let stone = |count: &u8| match count {
                0 => ItemStack::EMPTY.clone(),
                count => ItemStack::new(*count, &Item::STONE),
            };
            let slots: Vec<_> = before.iter().map(stone).collect();
            let (mut menu, chest, player) = chest_menu(&slots, stone(&cursor));
            let mut click = |slot, step| {
                let button = button << 2 | step;
                let result = menu.get_behaviour().drag_result(button, &player);
                menu.on_slot_click(slot, button, SlotActionType::QuickCraft, &player);
                result
            };
            assert!(click(-999, 0).is_none());
            for slot in 0..slots.len() as i32 {
                assert!(click(slot, 1).is_none());
            }
            let result = click(-999, 2).unwrap();
            for (slot, stack) in &result.slots {
                assert!(chest.get_stack(*slot).are_equal(stack), "slot {slot}");
            }
            let cursor = menu.get_behaviour().cursor_stack.lock().unwrap().item_count;
            assert_eq!(cursor, result.cursor.item_count);
            let counts: Vec<_> = result
                .slots
                .iter()
                .map(|(_, stack)| stack.item_count)
                .collect();
            (counts, cursor)
        };
        assert_eq!(dragged(10, &[0, 0, 5], LEFT), (vec![3, 3, 8], 1));
        assert_eq!(dragged(10, &[63, 0], LEFT), (vec![64, 5], 4));
        assert_eq!(dragged(10, &[0, 7], RIGHT), (vec![1, 8], 8));
        // The game clicks a single slot instead.
        assert_eq!(dragged(10, &[60], LEFT), (vec![64], 6));
        assert_eq!(dragged(10, &[60], RIGHT), (vec![61], 9));
    }

    /// Vanilla `isValidQuickcraftType`: only 0 to 2 are mouse buttons, and 2 is for creative.
    #[test]
    fn a_drag_with_a_wrong_button_makes_no_items() {
        for button in [2, 3] {
            let diamonds = ItemStack::new(2, &Item::DIAMOND);
            let (mut menu, chest, player) = chest_menu(&[], diamonds);
            for (slot, step) in [(-999, 0), (0, 1), (1, 1), (-999, 2)] {
                menu.on_slot_click(
                    slot,
                    button << 2 | step,
                    SlotActionType::QuickCraft,
                    &player,
                );
            }
            let counts = [0, 1].map(|slot| chest.get_stack(slot).item_count);
            assert_eq!(counts, [0, 0], "button {button}");
            let cursor = menu.get_behaviour().cursor_stack.lock().unwrap().item_count;
            assert_eq!(cursor, 2, "button {button}");
        }
    }

    #[test]
    fn a_cursor_above_the_limit_picks_up_nothing() {
        let swords = ItemStack::new(3, &Item::IRON_SWORD);
        let (mut menu, chest, player) = chest_menu(std::slice::from_ref(&swords), swords.clone());
        menu.on_slot_click(1, 0, SlotActionType::PickupAll, &player);
        assert_eq!(chest.get_stack(0).item_count, 3);
        let cursor = menu.get_behaviour().cursor_stack.lock().unwrap().item_count;
        assert_eq!(cursor, 3);
    }

    #[test]
    fn shift_clicking_moves_between_a_hopper_and_the_player() {
        let player = TestPlayer::new();
        let hopper = Arc::new(crate::SimpleInventory::new(5));
        let mut menu = crate::generic_container_screen_handler::create_hopper(
            1,
            &player.0,
            hopper.clone(),
            &player,
        );
        let first_player_slot = 5;
        let dirt = ItemStack::new(3, &Item::DIRT);
        menu.get_behaviour().slots[first_player_slot].set_stack(dirt);

        menu.on_slot_click(
            first_player_slot as i32,
            0,
            SlotActionType::QuickMove,
            &player,
        );
        assert_eq!(hopper.get_stack(0).item_count, 3);

        menu.on_slot_click(0, 0, SlotActionType::QuickMove, &player);
        assert_eq!(hopper.get_stack(0).item_count, 0);
        let last = menu.get_behaviour().slots.last().unwrap().get_stack();
        assert_eq!(last.item_count, 3);
    }

    /// Vanilla `PICKUP_ALL` leaves full stacks for a second pass.
    #[test]
    fn double_clicking_collects_full_stacks_last() {
        let dirt = |count| ItemStack::new(count, &Item::DIRT);
        let (mut menu, chest, player) = chest_menu(&[dirt(64), dirt(10), dirt(20)], dirt(1));
        menu.on_slot_click(5, 0, SlotActionType::PickupAll, &player);
        let counts: Vec<_> = (0..3)
            .map(|slot| chest.get_stack(slot).item_count)
            .collect();
        assert_eq!(counts, [31, 0, 0]);
        let cursor = menu.get_behaviour().cursor_stack.lock().unwrap().item_count;
        assert_eq!(cursor, 64);
    }
}
