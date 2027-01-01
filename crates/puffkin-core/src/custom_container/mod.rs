//! Containers that plugins add, such as a crucible that melts two things into a third one.
//!
//! A plugin declares a [`ContainerKind`]. The server then does everything else: it saves the items,
//! shows them to everybody who looks inside, lets hoppers in and works off the recipes.

mod block;
mod entity;
mod event;
mod kind;
mod recipe;
mod screen;
#[cfg(test)]
mod tests;
mod work;

use std::any::Any;
use std::fmt::Display;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{
    Arc, Mutex, MutexGuard, OnceLock, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard,
};

use puffkin_data::item_stack::ItemStack;
use puffkin_inventory::slot_rules::{SlotRule, SlotRules};
use puffkin_inventory::{Clearable, Inventory, sync_read_items_from_nbt};
use puffkin_nbt::compound::NbtCompound;
use puffkin_nbt::tag::NbtTag;

pub use block::CustomContainerBlockEntity;
pub(crate) use block::{is_same_to_players, stays_on};
pub(crate) use entity::ContainerCarriers;
pub use entity::SAVED_IN_ENTITY;
pub use event::{
    ContainerAction, ContainerEvent, ContainerEvents, ContainerHolder, ContainerListener,
    ContainerPlace, SlotChange,
};
pub use kind::{ContainerKind, ContainerKinds, KindName, MAX_COUNT, SlotKind, SlotRole, slots_of};
pub use recipe::{ContainerRecipe, RecipePart};
pub use screen::CustomContainerScreenHandler;
pub(crate) use screen::shown_container;
pub use work::Work;

use crate::block::entities::{BlockEntityChanges, ContainerMetadata};
use crate::entity::player::Player;
use work::WorkState;

const KIND: &str = "kind";
const WORK: &str = "work";
const DATA: &str = "data";

/// The slots of a container of a plugin, and what is being made in it.
///
/// The items stay if the plugin is missing. Until it is back, nobody can put something in or take
/// something out.
pub struct CustomContainer {
    kind_name: Box<str>,
    /// Known once the container is in a world.
    kind: OnceLock<Arc<KindName>>,
    items: RwLock<Vec<ItemStack>>,
    slot_count: AtomicUsize,
    work: Mutex<WorkState>,
    /// What plugins save with it, by namespace.
    data: Mutex<NbtCompound>,
    /// What the plugin knows to be in the slots, if it wants to hear of changes.
    known: Mutex<Option<Known>>,
    viewers: Mutex<Vec<Arc<Player>>>,
    metadata: ContainerMetadata,
    changes: BlockEntityChanges,
    is_removed: AtomicBool,
    is_on_entity: bool,
}

struct Known {
    change_count: u32,
    items: Vec<ItemStack>,
}

impl CustomContainer {
    #[must_use]
    pub fn new(kind: &Arc<KindName>) -> Self {
        let container = Self::with(&kind.name, ContainerMetadata::default(), Vec::new());
        container.find_kind(|_| kind.clone());
        container
    }

    fn with(kind_name: &str, metadata: ContainerMetadata, items: Vec<ItemStack>) -> Self {
        Self {
            kind_name: kind_name.into(),
            kind: OnceLock::new(),
            slot_count: AtomicUsize::new(items.len()),
            items: RwLock::new(items),
            work: Mutex::default(),
            data: Mutex::default(),
            known: Mutex::default(),
            viewers: Mutex::default(),
            metadata,
            changes: BlockEntityChanges::new(),
            is_removed: AtomicBool::new(false),
            is_on_entity: false,
        }
    }

    #[must_use]
    pub fn from_nbt(nbt: &NbtCompound) -> Self {
        // The kind says how many slots there are, but its plugin can be missing.
        let slots = nbt.get_list("Items").unwrap_or_default().iter();
        let slots = slots.filter_map(|item| item.extract_compound()?.get_numeric_byte("Slot"));
        let count = slots.map(|slot| usize::from(slot as u8) + 1).max();
        let mut items = vec![ItemStack::EMPTY.clone(); count.unwrap_or(0)];
        sync_read_items_from_nbt(nbt, &mut items);
        let kind_name = nbt.get_string(KIND).unwrap_or_default();
        let container = Self::with(kind_name, ContainerMetadata::from_nbt(nbt), items);
        if let Some(work) = nbt.get_compound(WORK) {
            *container.lock_work() = WorkState::from_nbt(work);
        }
        if let Some(data) = nbt.get_compound(DATA) {
            lock(&container.data).clone_from(data);
        }
        container
    }

    #[must_use]
    pub fn to_nbt(&self) -> NbtCompound {
        let mut nbt = NbtCompound::new();
        self.write_nbt(&mut nbt);
        nbt
    }

    pub fn write_nbt(&self, nbt: &mut NbtCompound) {
        nbt.put_string(KIND, self.kind_name.to_string());
        // Held for the items as well, so that nothing gets done in between.
        let work = self.lock_work();
        if let Some(work) = work.to_nbt() {
            nbt.put_compound(WORK, work);
        }
        self.write_inventory_nbt(nbt, true);
        drop(work);
        let data = lock(&self.data).clone();
        if !data.is_empty() {
            nbt.put_compound(DATA, data);
        }
        self.metadata.write_nbt(nbt);
    }

    /// What a plugin saved with it under this name.
    #[must_use]
    pub fn data(&self, namespace: &str, key: &str) -> Option<NbtTag> {
        lock(&self.data).get_compound(namespace)?.get(key).cloned()
    }

    /// Saves something with it, or removes it again.
    pub fn set_data(&self, namespace: &str, key: &str, value: Option<NbtTag>) {
        let mut data = lock(&self.data);
        let mut of_namespace = data.get_compound(namespace).cloned().unwrap_or_default();
        if let Some(value) = value {
            of_namespace.put(key, value);
        } else {
            of_namespace.child_tags.remove(key);
        }
        if of_namespace.is_empty() {
            data.child_tags.remove(namespace);
        } else {
            data.put_compound(namespace, of_namespace);
        }
        drop(data);
        self.changes.mark_unsaved();
    }

    /// The timers go on without marking the container as unsaved.
    fn has_unsaved_work(&self, saved: &NbtCompound) -> bool {
        self.lock_work().to_nbt().as_ref() != saved.get_compound(WORK)
    }

    fn find_kind(&self, find: impl FnOnce(&str) -> Arc<KindName>) {
        self.kind.get_or_init(|| find(&self.kind_name));
        // Everything that is put in from now on is a change.
        let kind = self.kind();
        if kind.is_some_and(|kind| kind.listener_for(ContainerEvents::CHANGED).is_some()) {
            *lock(&self.known) = Some(Known {
                change_count: self.count(),
                items: self.read_items().clone(),
            });
        }
    }

    #[must_use]
    pub fn kind_name(&self) -> &str {
        &self.kind_name
    }

    /// What the plugin declared, while it runs.
    #[must_use]
    pub fn kind(&self) -> Option<Arc<ContainerKind>> {
        let kind = self.kind.get()?.kind()?;
        if self.slot_count.load(Ordering::Acquire) < kind.slot_count() {
            let mut items = self.items.write().unwrap_or_else(PoisonError::into_inner);
            if items.len() < kind.slot_count() {
                items.resize_with(kind.slot_count(), || ItemStack::EMPTY.clone());
            }
            self.slot_count.store(items.len(), Ordering::Release);
        }
        Some(kind)
    }

    #[must_use]
    pub const fn metadata(&self) -> &ContainerMetadata {
        &self.metadata
    }

    /// Itself, if it is of this kind. `holder` is what it is on.
    fn if_of_kind(
        self: Arc<Self>,
        kind: &KindName,
        holder: impl Display,
    ) -> Result<Arc<Self>, String> {
        if self.kind_name == kind.name {
            return Ok(self);
        }
        let there = &self.kind_name;
        Err(format!("the {holder} has a container already: \"{there}\""))
    }

    /// Everybody who looks into it.
    #[must_use]
    pub fn viewers(&self) -> Vec<Arc<Player>> {
        lock(&self.viewers).clone()
    }

    /// Whether it is gone from the world. Screens that show it close then.
    #[must_use]
    pub fn is_removed(&self) -> bool {
        self.is_removed.load(Ordering::Acquire)
    }

    /// Nobody can change what is in it from now on, so that nothing gets lost or doubled.
    fn remove(&self) {
        let _items = self.items.write().unwrap_or_else(PoisonError::into_inner);
        self.is_removed.store(true, Ordering::Release);
    }

    /// Removes it and returns what was in it.
    fn remove_with_items(&self) -> Vec<ItemStack> {
        let mut items = self.items.write().unwrap_or_else(PoisonError::into_inner);
        self.is_removed.store(true, Ordering::Release);
        std::mem::take(&mut *items)
    }

    /// Goes up with every change of the content, and when the plugin comes or goes.
    fn count(&self) -> u32 {
        let of_kind = self.kind.get().map_or(0, |kind| kind.change_count());
        self.changes.count().wrapping_add(of_kind)
    }

    /// How full it is, from 0 to 15. Only the slots that can be used count.
    #[must_use]
    pub fn comparator_signal(&self) -> u8 {
        let kind = self.kind();
        let items = self.read_items();
        let mut slots = 0;
        let mut fullness = 0.0;
        for (index, stack) in items.iter().enumerate() {
            let slot = kind.as_ref().map(|kind| kind.slot(index));
            if matches!(slot, Some(None)) && stack.is_empty() {
                continue;
            }
            slots += 1;
            if stack.is_empty() {
                continue;
            }
            let max_count = slot.flatten().map_or(MAX_COUNT, |slot| slot.max_count);
            let max_count = max_count.min(stack.get_max_stack_size());
            fullness += (f32::from(stack.item_count) / f32::from(max_count)).min(1.0);
        }
        if fullness == 0.0 {
            return 0;
        }
        // Vanilla `AbstractContainerMenu.getRedstoneSignalFromContainer`.
        (fullness / slots as f32 * 14.0) as u8 + 1
    }

    /// Tells the plugin what is different in the slots since the last time, if it wants to know.
    pub fn report_changes(self: &Arc<Self>, place: &ContainerPlace, player: Option<Arc<Player>>) {
        let Some(kind) = self.kind().filter(|_| !self.is_removed()) else {
            return;
        };
        let Some(listener) = kind.listener_for(ContainerEvents::CHANGED) else {
            return;
        };
        let changes = {
            let mut known = lock(&self.known);
            // Before the items, so that a change in between is found the next time.
            let change_count = self.count();
            if known
                .as_ref()
                .is_some_and(|known| known.change_count == change_count)
            {
                return;
            }
            let items = self.read_items().clone();
            let changes = known.as_ref().map(|known| known.compare(&items));
            *known = Some(Known {
                change_count,
                items,
            });
            changes.unwrap_or_default()
        };
        if !changes.is_empty() {
            let changed = ContainerAction::Changed { changes, player };
            listener.tell(self, place, changed);
        }
    }

    /// Whether there is something that [`Self::report_changes`] has to look at.
    fn has_unknown_changes(&self, kind: &ContainerKind) -> bool {
        kind.listener_for(ContainerEvents::CHANGED).is_some()
            && lock(&self.known)
                .as_ref()
                .is_none_or(|known| known.change_count != self.count())
    }

    /// Changes the slots without telling the plugin, because the container did it itself.
    fn change_items<T>(&self, change: impl FnOnce(&mut [ItemStack]) -> Option<T>) -> Option<T> {
        let mut known = lock(&self.known);
        let mut items = self.write_items()?;
        let before = known.is_some().then(|| items.clone());
        let result = change(&mut items)?;
        if let (Some(known), Some(before)) = (known.as_mut(), before) {
            for ((known, before), after) in known.items.iter_mut().zip(before).zip(items.iter()) {
                if !before.are_equal(after) {
                    known.clone_from(after);
                }
            }
        }
        drop(items);
        drop(known);
        self.changes.mark_changed();
        Some(result)
    }

    fn forget_viewer(&self, player: &Player) -> Option<Arc<Player>> {
        let mut viewers = lock(&self.viewers);
        let index = viewers
            .iter()
            .position(|viewer| std::ptr::eq(&raw const **viewer, player));
        index.map(|index| viewers.swap_remove(index))
    }

    /// Call this once the screen of a player is closed.
    pub fn remove_viewer(self: &Arc<Self>, place: &ContainerPlace, player: &Player) {
        if let Some(viewer) = self.forget_viewer(player) {
            self.tell(place, ContainerEvents::CLOSED, || {
                ContainerAction::Closed(viewer)
            });
        }
    }

    /// Whether players and hoppers can put the item into the slot, if it has room.
    fn takes(&self, slot: usize, stack: &ItemStack) -> bool {
        // What goes into a removed one would be gone.
        !self.is_removed() && self.kind().is_some_and(|kind| kind.takes(slot, stack))
    }

    fn tell(
        self: &Arc<Self>,
        place: &ContainerPlace,
        event: ContainerEvents,
        action: impl FnOnce() -> ContainerAction,
    ) {
        if let Some(kind) = self.kind()
            && let Some(listener) = kind.listener_for(event)
        {
            listener.tell(self, place, action());
        }
    }

    fn lock_work(&self) -> MutexGuard<'_, WorkState> {
        lock(&self.work)
    }

    fn read_items(&self) -> RwLockReadGuard<'_, Vec<ItemStack>> {
        self.items.read().unwrap_or_else(PoisonError::into_inner)
    }

    /// With room for all slots of the kind. `None` once the container is removed.
    fn write_items(&self) -> Option<RwLockWriteGuard<'_, Vec<ItemStack>>> {
        let _ = self.kind();
        let items = self.items.write().unwrap_or_else(PoisonError::into_inner);
        (!self.is_removed()).then_some(items)
    }
}

impl Known {
    fn compare(&self, items: &[ItemStack]) -> Vec<SlotChange> {
        let known = self.items.iter().chain(std::iter::repeat(ItemStack::EMPTY));
        items
            .iter()
            .zip(known)
            .enumerate()
            .filter(|(_, (after, before))| !after.are_equal(before))
            .map(|(slot, (after, before))| SlotChange {
                slot,
                before: before.clone(),
                after: after.clone(),
            })
            .collect()
    }
}

fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Clearable for CustomContainer {
    fn clear(&self) {
        if let Some(mut items) = self.write_items() {
            items.fill_with(|| ItemStack::EMPTY.clone());
        }
        self.mark_dirty();
    }
}

impl Inventory for CustomContainer {
    fn size(&self) -> usize {
        let of_kind = self.kind().map_or(0, |kind| kind.slot_count());
        self.slot_count.load(Ordering::Acquire).max(of_kind)
    }

    fn is_empty(&self) -> bool {
        self.read_items().iter().all(ItemStack::is_empty)
    }

    fn get_stack(&self, slot: usize) -> ItemStack {
        let items = self.read_items();
        items.get(slot).unwrap_or(ItemStack::EMPTY).clone()
    }

    fn all_stacks(&self, test: &mut dyn FnMut(&ItemStack) -> bool) -> bool {
        self.read_items().iter().all(test)
    }

    fn remove_stack(&self, slot: usize) -> ItemStack {
        let removed = self.write_items().and_then(|mut items| {
            let stack = items.get_mut(slot)?;
            Some(std::mem::replace(stack, ItemStack::EMPTY.clone()))
        });
        self.mark_dirty();
        removed.unwrap_or_else(|| ItemStack::EMPTY.clone())
    }

    fn remove_stack_specific(&self, slot: usize, amount: u8) -> ItemStack {
        let removed = self
            .write_items()
            .map(|mut items| puffkin_inventory::split_stack_slice(&mut items, slot, amount));
        self.mark_dirty();
        removed.unwrap_or_else(|| ItemStack::EMPTY.clone())
    }

    fn set_stack(&self, slot: usize, stack: ItemStack) {
        if let Some(mut items) = self.write_items()
            && let Some(place) = items.get_mut(slot)
        {
            *place = stack;
        }
        self.mark_dirty();
    }

    fn update_stack(&self, slot: usize, update: &mut dyn FnMut(&mut ItemStack) -> bool) -> bool {
        self.write_items()
            .is_some_and(|mut items| items.get_mut(slot).is_some_and(update))
    }

    fn mark_dirty(&self) {
        self.changes.mark_changed();
    }

    fn change_count(&self) -> Option<u32> {
        // A hopper that waits for the next change would not see that the entity is gone.
        (!self.is_on_entity).then(|| self.count())
    }

    fn is_valid_slot_for(&self, slot: usize, stack: &ItemStack) -> bool {
        self.takes(slot, stack) && self.get_stack(slot).item_count < self.get_max_count_in(slot)
    }

    fn get_max_count_in(&self, slot: usize) -> u8 {
        self.kind()
            .and_then(|kind| kind.slot(slot).map(|slot| slot.max_count))
            .unwrap_or(0)
    }

    fn slot_rules(&self, slot: usize) -> Option<(&SlotRules, usize)> {
        Some((&self.metadata.slot_rules, slot))
    }

    fn slot_rule(&self, slot: usize) -> Option<SlotRule> {
        // What was decided for this one container counts more than what its kind says.
        let rule = self.kind().map_or_else(kind::closed, |kind| {
            let own = self.metadata.slot_rules.get(slot);
            own.unwrap_or_else(|| kind.rule(slot))
        });
        Some(rule)
    }

    fn has_slot_rules(&self) -> bool {
        true
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}
