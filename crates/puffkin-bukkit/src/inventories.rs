//! Slots of entities, blocks and menus, and the containers plugins create for their menus.

use std::{
    any::Any,
    collections::HashMap,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
};

use pumpkin_core::{
    block::entities::hopper::HopperBlockEntity,
    entity::{EntityBase, living::prevents_equipment_drop, player::Player},
};
use pumpkin_data::{
    data_component_impl::EquipmentSlot, item::Item, item_stack::ItemStack, screen::WindowType,
    slot_ranges::get_slot_range,
};
use pumpkin_inventory::{
    Clearable, Inventory, gui_builder::GUIBuilder, screen_handler::ScreenHandler,
};
use pumpkin_protocol::java::client::play::COpenScreen;
use pumpkin_util::math::position::BlockPos;
use soulshale_abi::{
    ItemStack as Handle, Uuid,
    inventories::{Holder, MenuSpec, SlotContent, holder},
    item_stack,
};
use soulshale_plugin_host::{
    Text,
    api::{self, Caller, Error, Result},
};

use crate::{convert, entities, server::GameServer, world::WorldView};

/// Vanilla's slot numbers (`SlotRanges`) of what an entity wears and holds.
const MAIN_HAND: usize = 98;
const OFF_HAND: usize = 99;
const FEET: usize = 100;
const HEAD: usize = 103;
const BODY: usize = 105;
const SADDLE: usize = 106;
const ENDER_CHEST: usize = 200;
const ENDER_CHEST_LAST: usize = 226;
const CURSOR: usize = 499;

/// The player inventory's own numbers of the armour and the off hand.
const INVENTORY_FEET: usize = 36;
const INVENTORY_OFF_HAND: usize = 40;

const MAX_CONTAINER: u32 = 54;
const MAX_COUNT: i32 = 99;

/// Slots a plugin created. Every menu over them shows the same ones.
pub struct Container {
    slots: Mutex<Vec<ItemStack>>,
    version: AtomicU64,
}

impl Container {
    fn new(size: usize) -> Self {
        Self {
            slots: Mutex::new(vec![ItemStack::EMPTY.clone(); size]),
            version: AtomicU64::new(1),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Vec<ItemStack>> {
        self.slots.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn change<R>(&self, slot: usize, change: impl FnOnce(&mut ItemStack) -> R) -> Option<R> {
        let result = self.lock().get_mut(slot).map(change);
        self.version.fetch_add(1, Relaxed);
        result
    }
}

impl Clearable for Container {
    fn clear(&self) {
        self.lock().fill_with(|| ItemStack::EMPTY.clone());
        self.version.fetch_add(1, Relaxed);
    }
}

impl Inventory for Container {
    fn size(&self) -> usize {
        self.lock().len()
    }

    fn is_empty(&self) -> bool {
        self.lock().iter().all(ItemStack::is_empty)
    }

    fn get_stack(&self, slot: usize) -> ItemStack {
        self.lock()
            .get(slot)
            .cloned()
            .unwrap_or_else(|| ItemStack::EMPTY.clone())
    }

    fn remove_stack(&self, slot: usize) -> ItemStack {
        self.change(slot, |stack| {
            std::mem::replace(stack, ItemStack::EMPTY.clone())
        })
        .unwrap_or_else(|| ItemStack::EMPTY.clone())
    }

    fn remove_stack_specific(&self, slot: usize, amount: u8) -> ItemStack {
        self.change(slot, |stack| stack.split(amount))
            .unwrap_or_else(|| ItemStack::EMPTY.clone())
    }

    fn set_stack(&self, slot: usize, stack: ItemStack) {
        self.change(slot, |old| *old = stack);
    }

    fn update_stack(&self, slot: usize, update: &mut dyn FnMut(&mut ItemStack) -> bool) -> bool {
        self.change(slot, update).unwrap_or(false)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// The containers plugins created and did not release.
#[derive(Default)]
pub struct Containers {
    last: AtomicU64,
    containers: Mutex<HashMap<u64, Arc<Container>>>,
}

impl Containers {
    fn lock(&self) -> MutexGuard<'_, HashMap<u64, Arc<Container>>> {
        self.containers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn add(&self, size: usize) -> u64 {
        let id = self.last.fetch_add(1, Relaxed) + 1;
        self.lock().insert(id, Arc::new(Container::new(size)));
        id
    }

    fn get(&self, id: u64) -> Result<Arc<Container>> {
        self.lock()
            .get(&id)
            .cloned()
            .ok_or_else(|| Error::not_found("no such container"))
    }
}

fn no_slot() -> Error {
    Error::invalid("no such slot")
}

const fn index(slot: u32) -> usize {
    slot as usize
}

/// Puts a stack into the player inventory and shows it to everyone who sees it.
fn put_in_inventory(player: &Player, slot: usize, stack: ItemStack) {
    player.inventory().set_stack(slot, stack.clone());
    player.sync_hand_slot(slot, stack.clone());
    let worn = match slot {
        36 => EquipmentSlot::FEET,
        37 => EquipmentSlot::LEGS,
        38 => EquipmentSlot::CHEST,
        39 => EquipmentSlot::HEAD,
        _ => return,
    };
    player
        .living_entity
        .send_equipment_changes(&[(worn, stack)]);
}

/// What a player drops when dying.
pub fn drops(player: &Player) -> Vec<ItemStack> {
    let inventory = player.inventory();
    (0..inventory.size())
        .map(|slot| inventory.get_stack(slot))
        .filter(|stack| !stack.is_empty() && !prevents_equipment_drop(stack))
        .collect()
}

const fn equipment(slot: usize) -> Option<EquipmentSlot> {
    Some(match slot {
        MAIN_HAND => EquipmentSlot::MAIN_HAND,
        OFF_HAND => EquipmentSlot::OFF_HAND,
        FEET => EquipmentSlot::FEET,
        101 => EquipmentSlot::LEGS,
        102 => EquipmentSlot::CHEST,
        HEAD => EquipmentSlot::HEAD,
        BODY => EquipmentSlot::BODY,
        SADDLE => EquipmentSlot::SADDLE,
        _ => return None,
    })
}

/// The player inventory's number of a slot named as in `/item`.
fn inventory_slot(player: &Player, slot: usize) -> Option<usize> {
    match slot {
        0..INVENTORY_FEET => Some(slot),
        MAIN_HAND => Some(player.inventory().get_selected_slot().into()),
        OFF_HAND => Some(INVENTORY_OFF_HAND),
        FEET..=HEAD => Some(slot - FEET + INVENTORY_FEET),
        _ => None,
    }
}

fn named_slot(name: &str) -> Result<usize> {
    match get_slot_range(name) {
        Some([slot]) => Ok(*slot),
        _ => Err(no_slot()),
    }
}

fn cursor(player: &Player) -> Arc<Mutex<ItemStack>> {
    menu(player)
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get_behaviour()
        .cursor_stack
        .clone()
}

pub fn menu(player: &Player) -> Arc<Mutex<dyn ScreenHandler>> {
    player
        .current_screen_handler
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

fn get(entity: &dyn EntityBase, slot: usize) -> Result<ItemStack> {
    if let Some(player) = entity.get_player() {
        return match slot {
            ENDER_CHEST..=ENDER_CHEST_LAST => {
                Ok(player.ender_chest_inventory.get_stack(slot - ENDER_CHEST))
            }
            CURSOR => Ok(cursor(player)
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()),
            // no player inventory slot, but any entity can wear something there
            BODY | SADDLE => worn(player, slot),
            _ => inventory_slot(player, slot)
                .map(|slot| player.inventory().get_stack(slot))
                .ok_or_else(no_slot),
        };
    }
    worn(entity, slot)
}

fn worn(entity: &dyn EntityBase, slot: usize) -> Result<ItemStack> {
    let worn = equipment(slot).ok_or_else(no_slot)?;
    Ok(entities::living(entity)?
        .entity_equipment
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&worn))
}

fn put(entity: &dyn EntityBase, slot: usize, stack: ItemStack) -> Result<()> {
    if let Some(player) = entity.get_player()
        && !matches!(slot, BODY | SADDLE)
    {
        match slot {
            ENDER_CHEST..=ENDER_CHEST_LAST => player
                .ender_chest_inventory
                .set_stack(slot - ENDER_CHEST, stack),
            CURSOR => {
                *cursor(player)
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner) = stack;
            }
            _ => {
                let slot = inventory_slot(player, slot).ok_or_else(no_slot)?;
                put_in_inventory(player, slot, stack);
            }
        }
        return Ok(());
    }
    if let Some(worn) = equipment(slot) {
        let living = entities::living(entity)?;
        living
            .entity_equipment
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .put(&worn, stack.clone());
        living.send_equipment_changes(&[(worn, stack)]);
        return Ok(());
    }
    entity
        .get_mob()
        .is_some_and(|mob| mob.set_inventory_slot(slot, stack))
        .then_some(())
        .ok_or_else(no_slot)
}

/// Moves up to `count` items as a click would: onto an empty slot or an equal stack.
fn moved(from: &mut ItemStack, to: &mut ItemStack, count: u32) -> u32 {
    let room = if to.is_empty() {
        from.get_max_stack_size()
    } else if to.are_items_and_components_equal(from) {
        to.get_max_stack_size().saturating_sub(to.item_count)
    } else {
        0
    };
    let count = crate::items::count(count).min(room).min(from.item_count);
    if count == 0 {
        return 0;
    }
    let part = from.split(count);
    if to.is_empty() {
        *to = part;
    } else {
        to.increment(count);
    }
    if from.item_count == 0 {
        *from = ItemStack::EMPTY.clone();
    }
    count.into()
}

/// The slots a [`Holder`] stands for.
enum Slots {
    Player(Arc<Player>),
    Inventory(Arc<dyn Inventory>),
    Menu(Arc<Player>),
}

impl Slots {
    fn len(&self) -> usize {
        match self {
            Self::Player(player) => player.inventory().size().min(INVENTORY_OFF_HAND + 1),
            Self::Inventory(inventory) => inventory.size(),
            Self::Menu(player) => menu_len(player),
        }
    }

    fn get(&self, slot: usize) -> ItemStack {
        match self {
            Self::Player(player) => player.inventory().get_stack(slot),
            Self::Inventory(inventory) => inventory.get_stack(slot),
            Self::Menu(player) => {
                menu_slot(player, slot).unwrap_or_else(|| ItemStack::EMPTY.clone())
            }
        }
    }

    fn set(&self, slot: usize, stack: ItemStack) {
        match self {
            Self::Player(player) => put_in_inventory(player, slot, stack),
            Self::Inventory(inventory) => {
                inventory.set_stack(slot, stack);
                inventory.mark_dirty();
            }
            Self::Menu(player) => {
                set_menu_slot(player, slot, stack);
            }
        }
    }

    /// The numbers of `count` slots from `first` on.
    fn range(&self, first: u32, count: usize) -> Result<std::ops::Range<usize>> {
        let first = index(first);
        let end = first.checked_add(count).filter(|end| *end <= self.len());
        end.map(|end| first..end).ok_or_else(no_slot)
    }
}

fn menu_len(player: &Player) -> usize {
    menu(player)
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get_behaviour()
        .slots
        .len()
}

fn menu_slot(player: &Player, slot: usize) -> Option<ItemStack> {
    let menu = menu(player);
    let menu = menu.lock().unwrap_or_else(PoisonError::into_inner);
    menu.get_behaviour()
        .slots
        .get(slot)
        .map(|slot| slot.get_cloned_stack())
}

fn set_menu_slot(player: &Player, slot: usize, stack: ItemStack) -> Option<()> {
    let menu = menu(player);
    let mut menu = menu.lock().unwrap_or_else(PoisonError::into_inner);
    menu.get_behaviour().slots.get(slot)?.set_stack(stack);
    menu.send_content_updates();
    Some(())
}

/// The menus that are nothing but slots. Workstations need the block's own logic.
fn window(menu_type: &str) -> Option<(WindowType, usize)> {
    Some(match menu_type.strip_prefix("minecraft:")? {
        "generic_9x1" => (WindowType::Generic9x1, 9),
        "generic_9x2" => (WindowType::Generic9x2, 18),
        "generic_9x3" => (WindowType::Generic9x3, 27),
        "generic_9x4" => (WindowType::Generic9x4, 36),
        "generic_9x5" => (WindowType::Generic9x5, 45),
        "generic_9x6" => (WindowType::Generic9x6, 54),
        "generic_3x3" => (WindowType::Generic3x3, 9),
        "crafter_3x3" => (WindowType::Crafter3x3, 9),
        "hopper" => (WindowType::Hopper, 5),
        "shulker_box" => (WindowType::ShulkerBox, 27),
        _ => return None,
    })
}

impl WorldView {
    fn holder(&self, holder: &Holder) -> Result<Slots> {
        let gone = || Error::not_found("no container there");
        Ok(match holder.kind {
            holder::ENTITY => {
                if let Ok(player) = self.player(holder.entity) {
                    Slots::Player(player)
                } else {
                    let entity = self.entity(holder.entity)?;
                    Slots::Inventory(entity.get_container_inventory().ok_or_else(gone)?)
                }
            }
            holder::BLOCK | holder::BLOCK_ENTITY => {
                let pos = convert::block_pos(holder.pos);
                let own = self.block_inventory(&pos).ok_or_else(gone)?;
                Slots::Inventory(if holder.kind == holder::BLOCK {
                    HopperBlockEntity::get_container_at(&self.world, &pos).unwrap_or(own)
                } else {
                    own
                })
            }
            holder::CONTAINER => Slots::Inventory(self.game.containers.get(holder.container)?),
            holder::MENU => Slots::Menu(self.player(holder.entity)?),
            _ => return Err(Error::invalid("no such holder")),
        })
    }

    fn block_inventory(&self, pos: &BlockPos) -> Option<Arc<dyn Inventory>> {
        self.world.get_block_entity(pos)?.get_inventory()
    }

    /// A stack as its number and count when that says all, else as a handle.
    fn content(&self, stack: ItemStack) -> SlotContent {
        let plain = stack.is_empty() || stack.patch.is_empty();
        SlotContent {
            item: if stack.is_empty() {
                0
            } else {
                stack.item.id.into()
            },
            count: if stack.is_empty() {
                0
            } else {
                stack.item_count.into()
            },
            stack: if plain {
                item_stack::EMPTY
            } else {
                self.game.stacks.add(stack)
            },
        }
    }

    fn stack_of(&self, content: &SlotContent) -> Result<ItemStack> {
        if content.stack != item_stack::EMPTY {
            return self.game.stacks.get(content.stack);
        }
        if content.item == 0 || content.count <= 0 {
            return Ok(ItemStack::EMPTY.clone());
        }
        let item = u16::try_from(content.item)
            .ok()
            .and_then(Item::from_id)
            .ok_or_else(|| Error::invalid("no such item"))?;
        let count = u8::try_from(content.count.min(MAX_COUNT)).unwrap_or(1);
        Ok(ItemStack::new(count, item))
    }
}

impl api::InventoriesRead for WorldView {
    fn slot(&self, holder: Uuid, slot: &str) -> Result<Handle> {
        let stack = get(self.entity(holder)?.as_ref(), named_slot(slot)?)?;
        Ok(self.game.stacks.add(stack))
    }

    fn menu_slot(&self, player: Uuid, slot: u32) -> Result<Handle> {
        let stack = menu_slot(&*self.player(player)?, index(slot)).ok_or_else(no_slot)?;
        Ok(self.game.stacks.add(stack))
    }

    fn menu_cursor(&self, player: Uuid) -> Result<Handle> {
        let stack = get(self.player(player)?.as_ref(), CURSOR)?;
        Ok(self.game.stacks.add(stack))
    }

    fn holder_size(&self, holder: &Holder) -> Result<u32> {
        Ok(convert::count(self.holder(holder)?.len()))
    }

    fn slots(&self, holder: &Holder, first: u32, out: &mut [Handle]) -> Result<()> {
        let slots = self.holder(holder)?;
        for (slot, out) in slots.range(first, out.len())?.zip(out) {
            *out = self.game.stacks.add(slots.get(slot));
        }
        Ok(())
    }

    fn slot_contents(&self, holder: &Holder, first: u32, out: &mut [SlotContent]) -> Result<()> {
        let slots = self.holder(holder)?;
        for (slot, out) in slots.range(first, out.len())?.zip(out) {
            *out = self.content(slots.get(slot));
        }
        Ok(())
    }
}

impl api::InventoriesWrite for WorldView {
    fn set_slot(&mut self, holder: Uuid, slot: &str, stack: Handle) -> Result<()> {
        let stack = self.game.stacks.get(stack)?;
        put(self.entity(holder)?.as_ref(), named_slot(slot)?, stack)
    }

    fn give(&mut self, player: Uuid, stack: Handle) -> Result<()> {
        let mut stack = self.game.stacks.get(stack)?;
        let player = self.player(player)?;
        player.inventory().insert_stack_anywhere(&mut stack);
        if !stack.is_empty() {
            player.drop_item(stack);
        }
        player.sync_inventory_to_client();
        Ok(())
    }

    fn open_menu(&mut self, player: Uuid, spec: &MenuSpec) -> Result<u32> {
        let player = self.player(player)?;
        let (window, size) = window(&convert::qualified(convert::str_of(&spec.menu_type)?))
            .filter(|_| spec.bound == 0)
            .ok_or_else(Error::unsupported)?;
        let container = if spec.container == 0 {
            let own = Container::new(size);
            for item in convert::items_of(&spec.items)? {
                own.set_stack(index(item.slot), self.game.stacks.get(item.stack)?);
            }
            Arc::new(own)
        } else {
            self.game.containers.get(spec.container)?
        };
        if container.size() < size {
            return Err(Error::invalid("the container is smaller than the menu"));
        }
        let title = convert::raw_text(&spec.title)?;
        player.increment_screen_handler_sync_id();
        let id = player.screen_handler_sync_id.load(Relaxed);
        let menu = GUIBuilder::new(window, container).build(id, player.inventory());
        self.game.closing.store(true, Relaxed);
        player.open_handled_screen_direct(Arc::new(Mutex::new(menu)), &title);
        self.game.closing.store(false, Relaxed);
        Ok(id.into())
    }

    fn set_menu_slot(&mut self, player: Uuid, slot: u32, stack: Handle) -> Result<()> {
        let stack = self.game.stacks.get(stack)?;
        set_menu_slot(&*self.player(player)?, index(slot), stack).ok_or_else(no_slot)
    }

    fn close_menu(&mut self, player: Uuid) -> Result<()> {
        let player = self.player(player)?;
        self.game.closing.store(true, Relaxed);
        player.close_handled_screen();
        self.game.closing.store(false, Relaxed);
        Ok(())
    }

    fn set_menu_title(&mut self, player: Uuid, title: Text<'_>) -> Result<()> {
        let player = self.player(player)?;
        let menu = menu(&player);
        let mut menu = menu.lock().unwrap_or_else(PoisonError::into_inner);
        let window = menu
            .window_type()
            .ok_or_else(|| Error::invalid("the player has no menu open"))?;
        // The client keeps the menu when its id comes again, but forgets the slots
        player.try_send_client_packet(&COpenScreen::new(
            menu.sync_id().into(),
            (window as i32).into(),
            &convert::text(title),
        ));
        menu.sync_state();
        Ok(())
    }

    fn set_menu_cursor(&mut self, player: Uuid, stack: Handle) -> Result<()> {
        let stack = self.game.stacks.get(stack)?;
        let player = self.player(player)?;
        put(player.as_ref(), CURSOR, stack)?;
        player.sync_inventory_to_client();
        Ok(())
    }

    fn broadcast_changes(&mut self, player: Uuid) -> Result<()> {
        self.player(player)?.sync_inventory_to_client();
        Ok(())
    }

    fn move_slot(&mut self, holder: Uuid, from: &str, to: &str, count: u32) -> Result<u32> {
        let (from, to) = (named_slot(from)?, named_slot(to)?);
        if from == to {
            return Err(Error::invalid("the same slot twice"));
        }
        let entity = self.entity(holder)?;
        let mut source = get(entity.as_ref(), from)?;
        let mut target = get(entity.as_ref(), to)?;
        let count = moved(&mut source, &mut target, count);
        if count > 0 {
            put(entity.as_ref(), from, source)?;
            put(entity.as_ref(), to, target)?;
        }
        Ok(count)
    }

    fn swap_slots(&mut self, holder: Uuid, a: &str, b: &str) -> Result<()> {
        let (a, b) = (named_slot(a)?, named_slot(b)?);
        let entity = self.entity(holder)?;
        let (first, second) = (get(entity.as_ref(), a)?, get(entity.as_ref(), b)?);
        put(entity.as_ref(), a, second)?;
        put(entity.as_ref(), b, first)
    }

    fn take_into(
        &mut self,
        holder: Uuid,
        slot: &str,
        container: u64,
        container_slot: u32,
        count: u32,
    ) -> Result<u32> {
        let slot = named_slot(slot)?;
        let container = self.game.containers.get(container)?;
        let entity = self.entity(holder)?;
        let mut source = get(entity.as_ref(), slot)?;
        let count = container
            .change(index(container_slot), |target| {
                moved(&mut source, target, count)
            })
            .ok_or_else(no_slot)?;
        if count > 0 {
            put(entity.as_ref(), slot, source)?;
        }
        Ok(count)
    }

    fn set_slots(&mut self, holder: &Holder, first: u32, stacks: &[Handle]) -> Result<()> {
        let slots = self.holder(holder)?;
        for (slot, stack) in slots.range(first, stacks.len())?.zip(stacks) {
            slots.set(slot, self.game.stacks.get(*stack)?);
        }
        Ok(())
    }

    fn set_slot_contents(
        &mut self,
        holder: &Holder,
        first: u32,
        contents: &[SlotContent],
    ) -> Result<()> {
        let slots = self.holder(holder)?;
        for (slot, content) in slots.range(first, contents.len())?.zip(contents) {
            slots.set(slot, self.stack_of(content)?);
        }
        Ok(())
    }
}

impl api::InventoriesGlobal for GameServer {
    fn create_container(&self, _: &Caller<'_>, size: u32) -> Result<u64> {
        if size == 0 || size > MAX_CONTAINER {
            return Err(Error::invalid("a container has 1 to 54 slots"));
        }
        Ok(self.containers.add(index(size)))
    }

    fn release_container(&self, _: &Caller<'_>, container: u64) -> Result<()> {
        self.containers.lock().remove(&container);
        Ok(())
    }

    fn container_slot(&self, _: &Caller<'_>, container: u64, slot: u32) -> Result<Handle> {
        let stack = self.containers.get(container)?.get_stack(index(slot));
        Ok(self.stacks.add(stack))
    }

    fn set_container_slot(
        &self,
        _: &Caller<'_>,
        container: u64,
        slot: u32,
        stack: Handle,
    ) -> Result<()> {
        let stack = self.stacks.get(stack)?;
        self.containers
            .get(container)?
            .change(index(slot), |old| *old = stack)
            .ok_or_else(no_slot)
    }

    fn container_version(&self, _: &Caller<'_>, container: u64) -> Result<u64> {
        Ok(self.containers.get(container)?.version.load(Relaxed))
    }
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "a test may panic")]
mod tests {
    use super::*;

    #[test]
    fn moving_items_neither_copies_nor_loses_any() {
        let stone = |count| ItemStack::new(count, &Item::STONE);
        for (from, to, count, expected) in [
            (stone(10), ItemStack::EMPTY.clone(), 4, (6, 4)),
            (stone(10), ItemStack::EMPTY.clone(), 99, (0, 10)),
            (stone(10), stone(60), 10, (6, 64)),
            (stone(10), ItemStack::new(1, &Item::DIRT), 10, (10, 1)),
        ] {
            let (mut from, mut to) = (from, to);
            let total = from.item_count + to.item_count;
            moved(&mut from, &mut to, count);
            assert_eq!((from.item_count, to.item_count), expected);
            assert_eq!(from.item_count + to.item_count, total);
        }
    }

    #[test]
    fn the_version_changes_with_every_change() {
        let containers = Containers::default();
        let container = containers.get(containers.add(9)).unwrap();
        let before = container.version.load(Relaxed);
        container.set_stack(0, ItemStack::new(1, &Item::STONE));
        container.remove_stack(0);
        assert_eq!(container.version.load(Relaxed), before + 2);
    }
}
