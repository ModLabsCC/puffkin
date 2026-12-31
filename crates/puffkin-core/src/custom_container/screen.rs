//! What players see of a container.
//!
//! The client has rules of its own for some screens: the fuel slot of a furnace is only for fuel. It
//! sends every click all the same, and the server decides and corrects what the client shows.

use std::any::Any;
use std::sync::{Arc, Mutex};

use puffkin_data::item_stack::ItemStack;
use puffkin_data::screen::WindowType;
use puffkin_inventory::player::player_inventory::PlayerInventory;
use puffkin_inventory::screen_handler::{
    InventoryPlayer, ScreenHandler, ScreenHandlerBehaviour, ScreenHandlerFactory, ScreenProperty,
    SharedScreenHandler,
};
use puffkin_inventory::slot::{NormalSlot, Slot};
use puffkin_inventory::{Inventory, PropertyDelegate};
use puffkin_util::text::TextComponent;

use super::kind::SlotRole;
use super::{
    ContainerAction, ContainerEvents, ContainerHolder, ContainerKind, ContainerPlace,
    CustomContainer, lock,
};
use crate::entity::player::Player;

/// Vanilla `BrewingStandBlockEntity`: `brewTime` starts here and counts down.
const BREW_TIME: u32 = 400;
/// Vanilla `BrewingStandBlockEntity.FUEL_USES`.
const FUEL_USES: u32 = 20;

pub struct CustomContainerScreenHandler {
    pub container: Arc<CustomContainer>,
    kind: Arc<ContainerKind>,
    pub place: ContainerPlace,
    behaviour: ScreenHandlerBehaviour,
}

struct ContainerSlot {
    slot: NormalSlot,
    container: Arc<CustomContainer>,
    kind: Arc<ContainerKind>,
}

impl Slot for ContainerSlot {
    fn get_inventory(&self) -> Arc<dyn Inventory> {
        self.slot.get_inventory()
    }

    fn get_index(&self) -> usize {
        self.slot.get_index()
    }

    fn set_id(&self, index: usize) {
        self.slot.set_id(index);
    }

    fn mark_dirty(&self) {
        self.slot.mark_dirty();
    }

    fn can_insert(&self, stack: &ItemStack) -> bool {
        self.container.takes(self.get_index(), stack)
    }

    fn can_take_items(&self, _player: &dyn InventoryPlayer) -> bool {
        self.can_take_for_pick_all()
    }

    fn can_take_for_pick_all(&self) -> bool {
        !self.container.is_removed() && self.kind.slot(self.get_index()).is_some()
    }

    fn get_max_item_count(&self) -> u8 {
        self.container.get_max_count_in(self.get_index())
    }
}

/// The flame and arrow of a furnace, or the bubbles and fuel of a brewing stand.
struct Gauges {
    container: Arc<CustomContainer>,
    kind: Arc<ContainerKind>,
}

impl Gauges {
    const fn count_of(screen: WindowType) -> u8 {
        match screen {
            WindowType::Furnace | WindowType::BlastFurnace | WindowType::Smoker => 4,
            WindowType::BrewingStand => 2,
            _ => 0,
        }
    }

    /// `part` of `whole`, for a gauge that goes up to `scale`.
    fn scaled(part: u32, whole: u32, scale: u32) -> u32 {
        let whole = u64::from(whole.max(1));
        let scaled = u64::from(part) * u64::from(scale) / whole;
        u32::try_from(scaled).unwrap_or(scale).min(scale)
    }
}

impl PropertyDelegate for Gauges {
    fn get_property(&self, index: i32) -> i32 {
        /// The client reads 16 bits with a sign.
        const MAX: u32 = i16::MAX as u32;
        let mut work = self.container.work();
        let is_working = work.spent > 0;
        if work.burn_left == 0 && self.kind.slots_with(SlotRole::Fuel).next().is_none() {
            // Without fuel, the flame shows that something is going on.
            work.burn_left = u32::from(is_working);
            work.burn_total = 1;
        }
        let value = if self.kind.screen == WindowType::BrewingStand {
            match index {
                0 if !is_working => 0,
                0 => BREW_TIME - Self::scaled(work.spent, work.total, BREW_TIME - 1),
                _ => Self::scaled(work.burn_left, work.burn_total, FUEL_USES)
                    .max(u32::from(work.burn_left > 0)),
            }
        } else {
            let (part, whole) = if index < 2 {
                (work.burn_left, work.burn_total)
            } else {
                (work.spent, work.total)
            };
            let is_part = index % 2 == 0;
            match (whole > MAX, is_part) {
                (false, true) => part.min(MAX),
                (false, false) => whole,
                (true, true) => Self::scaled(part, whole, MAX),
                (true, false) => MAX,
            }
        };
        value as i32
    }

    fn set_property(&self, _index: i32, _value: i32) {}

    fn get_properties_size(&self) -> i32 {
        i32::from(Self::count_of(self.kind.screen))
    }
}

impl CustomContainerScreenHandler {
    fn new(
        sync_id: u8,
        player_inventory: &Arc<PlayerInventory>,
        container: &Arc<CustomContainer>,
        kind: &Arc<ContainerKind>,
        place: &ContainerPlace,
    ) -> Self {
        let mut handler = Self {
            container: container.clone(),
            kind: kind.clone(),
            place: place.clone(),
            behaviour: ScreenHandlerBehaviour::new(sync_id, Some(kind.screen)),
        };
        let gauges: Arc<dyn PropertyDelegate> = Arc::new(Gauges {
            container: container.clone(),
            kind: kind.clone(),
        });
        for index in 0..Gauges::count_of(kind.screen) {
            handler.add_property(ScreenProperty::new(gauges.clone(), index));
        }
        for index in 0..kind.slot_count() {
            handler.add_slot(Arc::new(ContainerSlot {
                slot: NormalSlot::new(container.clone(), index),
                container: container.clone(),
                kind: kind.clone(),
            }));
        }
        let player_inventory: Arc<dyn Inventory> = player_inventory.clone();
        handler.add_player_slots(&player_inventory);
        handler
    }

    /// Moves a stack of the player into the slots that take it, first to its own kind.
    fn insert_into_container(&mut self, stack: &mut ItemStack) -> bool {
        let mut is_any = false;
        for into_empty in [false, true] {
            for index in 0..self.kind.slot_count() {
                if stack.is_empty() {
                    return true;
                }
                if self.kind.takes(index, stack)
                    && self.behaviour.slots[index].has_stack() != into_empty
                {
                    let index = index as i32;
                    is_any |= self.insert_item(stack, index, index + 1, false);
                }
            }
        }
        is_any
    }
}

impl ScreenHandler for CustomContainerScreenHandler {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn get_behaviour(&self) -> &ScreenHandlerBehaviour {
        &self.behaviour
    }

    fn get_behaviour_mut(&mut self) -> &mut ScreenHandlerBehaviour {
        &mut self.behaviour
    }

    fn can_use(&self, player: &dyn InventoryPlayer) -> bool {
        let is_same_kind = |kind| Arc::ptr_eq(&kind, &self.kind);
        let is_in_reach = match &self.place.holder {
            // The player checks the block.
            ContainerHolder::Block(_) => true,
            ContainerHolder::Entity(entity) => {
                let player = player.as_any().downcast_ref::<Player>();
                !entity.get_entity().is_removed()
                    && player.is_some_and(|player| player.is_near_container_on(entity.as_ref()))
            }
        };
        is_in_reach
            && !self.container.is_removed()
            && self.container.kind().is_some_and(is_same_kind)
    }

    fn quick_move(&mut self, _player: &dyn InventoryPlayer, slot_index: i32) -> ItemStack {
        let slot = self.behaviour.slots[slot_index as usize].clone();
        let clicked = slot.get_stack();
        let own_slots = self.kind.slot_count() as i32;
        if clicked.is_empty() || (slot_index < own_slots && !slot.can_take_for_pick_all()) {
            return ItemStack::EMPTY.clone();
        }
        let mut stack = clicked.clone();
        let main_end = own_slots + PlayerInventory::MAIN_SIZE as i32;
        let hotbar = main_end - PlayerInventory::HOTBAR_SIZE as i32;
        let is_moved = if slot_index < own_slots {
            self.insert_item(&mut stack, own_slots, main_end, true)
        } else if self.insert_into_container(&mut stack) {
            true
        } else if slot_index < hotbar {
            self.insert_item(&mut stack, hotbar, main_end, false)
        } else {
            self.insert_item(&mut stack, own_slots, hotbar, false)
        };
        if !is_moved || stack.item_count == clicked.item_count {
            return ItemStack::EMPTY.clone();
        }
        slot.set_stack(if stack.is_empty() {
            ItemStack::EMPTY.clone()
        } else {
            stack
        });
        clicked
    }
}

struct Factory<'a> {
    container: &'a Arc<CustomContainer>,
    kind: Arc<ContainerKind>,
    place: &'a ContainerPlace,
}

impl ScreenHandlerFactory for Factory<'_> {
    fn create_screen_handler(
        &self,
        sync_id: u8,
        player_inventory: &Arc<PlayerInventory>,
        _player: &dyn InventoryPlayer,
    ) -> Option<SharedScreenHandler> {
        Some(Arc::new(Mutex::new(CustomContainerScreenHandler::new(
            sync_id,
            player_inventory,
            self.container,
            &self.kind,
            self.place,
        ))))
    }

    fn get_display_name(&self) -> TextComponent {
        // The name of a block counts more as well.
        let name = match &self.place.holder {
            ContainerHolder::Block(_) => None,
            ContainerHolder::Entity(entity) => (**entity.get_entity().custom_name.load()).clone(),
        };
        name.unwrap_or_else(|| self.kind.title.clone())
    }
}

/// The container of a plugin that a screen shows, if it is one.
pub fn shown_container(
    screen: &SharedScreenHandler,
) -> Option<(Arc<CustomContainer>, ContainerPlace)> {
    lock(screen)
        .as_any()
        .downcast_ref::<CustomContainerScreenHandler>()
        .map(|screen| (screen.container.clone(), screen.place.clone()))
}

impl Player {
    /// The container of a plugin that the player looks into.
    ///
    /// While there is one, clicks in the world don't count. Clients don't know what a click opens, so
    /// they also send it for the other hand and use the held items.
    pub(crate) fn open_custom_container(&self) -> Option<Arc<CustomContainer>> {
        let screen = lock(&self.current_screen_handler).clone();
        shown_container(&screen).map(|(container, _)| container)
    }
}

impl CustomContainer {
    /// Shows it to a player. Returns whether that worked.
    pub fn open(self: &Arc<Self>, place: &ContainerPlace, player: &Arc<Player>) -> bool {
        let Some(kind) = self.kind() else {
            return false;
        };
        if (player.open_custom_container()).is_some_and(|open| Arc::ptr_eq(&open, self)) {
            return true;
        }
        let factory = Factory {
            container: self,
            kind,
            place,
        };
        let position = match &place.holder {
            ContainerHolder::Block(position) => Some(*position),
            ContainerHolder::Entity(_) => None,
        };
        // Before it opens, because the player can close it at any time from then on.
        lock(&self.viewers).push(player.clone());
        let is_open = player.open_handled_screen(&factory, position).is_some();
        if is_open {
            self.tell(place, ContainerEvents::OPENED, || {
                ContainerAction::Opened(player.clone())
            });
        } else {
            self.forget_viewer(player);
        }
        is_open
    }
}
