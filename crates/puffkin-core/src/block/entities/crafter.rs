use crate::block::entities::BlockEntity;
use crate::block::entities::BlockEntityChanges;
use crate::world::World;
use crate::world::loot::ContainerLoot;
use puffkin_data::Block;
use puffkin_data::block_properties::CrafterLikeProperties;
use puffkin_data::item_stack::ItemStack;
use puffkin_inventory::crafting::recipes::RecipeInputInventory;
use puffkin_inventory::slot_rules::SlotRules;
use puffkin_inventory::{
    Clearable, Inventory, PropertyDelegate, sync_read_items_from_nbt, sync_write_items_to_nbt,
};
use puffkin_nbt::compound::NbtCompound;
use puffkin_nbt::tag::NbtTag;
use puffkin_util::math::position::BlockPos;
use puffkin_world::world::BlockFlags;
use std::any::Any;
use std::array::from_fn;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{RwLock, Weak};

use super::pending_loot::PendingLoot;

pub struct CrafterBlockEntity {
    pub position: BlockPos,
    pub items: RwLock<[ItemStack; Self::INVENTORY_SIZE]>,
    pub disabled_slots: RwLock<[bool; Self::INVENTORY_SIZE]>,
    pub crafting_ticks_remaining: AtomicI32,
    pub triggered: AtomicBool,
    pub changes: BlockEntityChanges,
    pub metadata: super::ContainerMetadata,
    loot: PendingLoot,
}

impl BlockEntity for CrafterBlockEntity {
    fn write_nbt(&self, nbt: &mut NbtCompound) {
        if !self.loot.write_nbt(nbt) {
            self.write_inventory_nbt(nbt, true);
        }
        nbt.put_int(
            "crafting_ticks_remaining",
            self.crafting_ticks_remaining.load(Ordering::Relaxed),
        );
        nbt.put_int(
            "triggered",
            i32::from(self.triggered.load(Ordering::Relaxed)),
        );

        let disabled = self
            .disabled_slots
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let disabled_vec: Vec<i32> = disabled
            .iter()
            .enumerate()
            .filter_map(|(i, &d)| d.then_some(i as i32))
            .collect();
        nbt.put("disabled_slots", NbtTag::IntArray(disabled_vec));
        self.metadata.write_nbt(nbt);
    }

    fn from_nbt(nbt: &puffkin_nbt::compound::NbtCompound, position: BlockPos) -> Self
    where
        Self: Sized,
    {
        let mut crafter = Self {
            position,
            items: RwLock::new(from_fn(|_| ItemStack::EMPTY.clone())),
            disabled_slots: RwLock::new([false; Self::INVENTORY_SIZE]),
            crafting_ticks_remaining: AtomicI32::new(
                nbt.get_int("crafting_ticks_remaining").unwrap_or(0),
            ),
            triggered: AtomicBool::new(
                nbt.get_int("triggered")
                    .map_or_else(|| nbt.get_bool("triggered").unwrap_or(false), |t| t != 0),
            ),
            changes: BlockEntityChanges::new(),
            metadata: super::ContainerMetadata::from_nbt(nbt),
            loot: PendingLoot::from_nbt(nbt),
        };

        if !crafter.has_loot_table() {
            sync_read_items_from_nbt(
                nbt,
                crafter
                    .items
                    .get_mut()
                    .unwrap_or_else(std::sync::PoisonError::into_inner),
            );
        }

        if let Some(NbtTag::IntArray(disabled)) = nbt.get("disabled_slots") {
            let disabled_array = crafter
                .disabled_slots
                .get_mut()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            for &idx in disabled {
                if (0..Self::INVENTORY_SIZE as i32).contains(&idx) {
                    disabled_array[idx as usize] = true;
                }
            }
        }

        crafter
    }

    fn is_ticking(&self) -> bool {
        true
    }

    fn has_work(&self) -> bool {
        self.crafting_ticks_remaining.load(Ordering::Relaxed) > 0
    }

    fn tick(&self, world: &Arc<World>) {
        let remaining = self.crafting_ticks_remaining.load(Ordering::Relaxed);
        if remaining > 0 {
            let next = remaining - 1;
            self.crafting_ticks_remaining.store(next, Ordering::Relaxed);
            if next == 0 {
                let (block, state) = world.get_block_and_state(&self.position);
                if !block.works_like(&Block::CRAFTER) {
                    return;
                }
                let mut props = CrafterLikeProperties::from_state_id(state.id);
                if props.crafting {
                    props.crafting = false;
                    world.set_block_state(
                        &self.position,
                        props.to_state_id(block),
                        BlockFlags::NOTIFY_ALL,
                    );
                }
            }
        }
    }

    fn resource_location(&self) -> &'static str {
        Self::ID
    }

    fn get_position(&self) -> BlockPos {
        self.position
    }

    fn get_inventory(self: Arc<Self>) -> Option<Arc<dyn Inventory>> {
        Some(self)
    }

    fn changes(&self) -> Option<&BlockEntityChanges> {
        Some(&self.changes)
    }

    fn chunk_data_nbt(&self) -> Option<NbtCompound> {
        let mut nbt = NbtCompound::new();
        if !self.has_loot_table()
            && let Ok(items) = self.items.try_read()
        {
            sync_write_items_to_nbt(items.as_slice(), &mut nbt);
        }
        nbt.put_int(
            "crafting_ticks_remaining",
            self.crafting_ticks_remaining.load(Ordering::Relaxed),
        );
        nbt.put_int(
            "triggered",
            i32::from(self.triggered.load(Ordering::Relaxed)),
        );
        if let Ok(disabled) = self.disabled_slots.try_read() {
            let disabled_vec: Vec<i32> = disabled
                .iter()
                .enumerate()
                .filter_map(|(i, &d)| d.then_some(i as i32))
                .collect();
            nbt.put("disabled_slots", NbtTag::IntArray(disabled_vec));
        }
        Some(nbt)
    }

    fn sends_saved_update_tag() -> bool {
        false
    }

    fn update_packet_nbt(&self) -> Option<NbtCompound> {
        None
    }

    fn bedrock_block_actor_data(
        &self,
        _state_id: puffkin_data::BlockStateId,
    ) -> Option<NbtCompound> {
        let disabled = self.disabled_slots.try_read().ok()?;
        let mut mask = 0u16;
        for (i, &is_disabled) in disabled.iter().enumerate() {
            if is_disabled {
                mask |= 1 << i;
            }
        }
        Some(
            super::bedrock::BedrockBlockActorBuilder::new("Crafter", self.position)
                .put_short("disabled_slots", mask as i16)
                .put_int(
                    "crafting_ticks_remaining",
                    self.crafting_ticks_remaining.load(Ordering::Relaxed),
                )
                .finish(),
        )
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn apply_item_components(&self, stack: &ItemStack) {
        self.metadata.apply_item_components(stack);
        self.loot.apply_item_components(stack);
        let mut items = self
            .items
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        super::apply_container_items_to_slice(stack, &mut *items);
    }

    fn collect_pick_item_components(&self, stack: &mut ItemStack) {
        self.metadata.collect_item_components(stack);
        self.loot.collect_item_components(stack);
        let items = self
            .items
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        super::collect_container_items_from_slice(&*items, stack);
    }

    fn get_lock(&self) -> Option<puffkin_data::data_component_impl::LockImpl> {
        self.metadata.get_lock()
    }

    fn set_world(&self, world: Weak<World>) {
        self.loot.set_world(world);
    }

    fn loot_table_key(&self) -> Option<String> {
        self.loot.key()
    }

    fn has_loot_table(&self) -> bool {
        self.loot.is_pending()
    }

    fn unpack_loot_table_with(&self, generate: &mut dyn FnMut(String, i64) -> ContainerLoot) {
        if self.loot.unpack_into(&self.items, generate) {
            self.mark_dirty();
        }
    }

    fn get_custom_name(&self) -> Option<puffkin_util::text::TextComponent> {
        self.metadata.get_custom_name()
    }
}

impl CrafterBlockEntity {
    pub const INVENTORY_SIZE: usize = 9;
    pub const SLOT_DISABLED: i32 = 1;
    pub const SLOT_ENABLED: i32 = 0;
    pub const DATA_TRIGGERED: i32 = 9;
    pub const NUM_DATA: i32 = 10;
    pub const ID: &'static str = "minecraft:crafter";

    #[must_use]
    pub fn new(position: BlockPos) -> Self {
        Self {
            position,
            items: RwLock::new(from_fn(|_| ItemStack::EMPTY.clone())),
            disabled_slots: RwLock::new([false; Self::INVENTORY_SIZE]),
            crafting_ticks_remaining: AtomicI32::new(0),
            triggered: AtomicBool::new(false),
            changes: BlockEntityChanges::new(),
            metadata: super::ContainerMetadata::default(),
            loot: PendingLoot::default(),
        }
    }

    #[must_use]
    pub fn is_slot_disabled(&self, slot: usize) -> bool {
        slot < Self::INVENTORY_SIZE
            && self
                .disabled_slots
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)[slot]
    }

    pub fn set_slot_state(&self, slot: usize, enabled: bool) {
        if self.slot_can_be_disabled(slot) {
            let mut disabled = self
                .disabled_slots
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            disabled[slot] = !enabled;
            self.mark_dirty();
        }
    }

    #[must_use]
    pub fn slot_can_be_disabled(&self, slot: usize) -> bool {
        slot < Self::INVENTORY_SIZE
            && self
                .items
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)[slot]
                .is_empty()
    }

    pub fn set_triggered(&self, triggered: bool) {
        self.triggered.store(triggered, Ordering::Relaxed);
    }

    #[must_use]
    pub fn is_triggered(&self) -> bool {
        self.triggered.load(Ordering::Relaxed)
    }

    pub fn set_crafting_ticks_remaining(&self, ticks: i32) {
        self.crafting_ticks_remaining
            .store(ticks, Ordering::Relaxed);
    }

    /// Bukkit `Crafter.setCraftingTicks`. Also changes the block, because only the last tick does.
    pub fn change_crafting_ticks(&self, ticks: i32) {
        self.set_crafting_ticks_remaining(ticks.max(0));
        self.changes.mark_unsaved();
        let Some(world) = self.loot.world() else {
            return;
        };
        let (block, state) = world.get_block_and_state(&self.position);
        if !block.works_like(&Block::CRAFTER) {
            return;
        }
        let mut props = CrafterLikeProperties::from_state_id(state.id);
        props.crafting = ticks > 0;
        world.set_block_state(
            &self.position,
            props.to_state_id(block),
            BlockFlags::NOTIFY_LISTENERS,
        );
    }

    #[must_use]
    pub fn get_redstone_signal(&self) -> u8 {
        let items = self
            .items
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let disabled = self
            .disabled_slots
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut count = 0;
        for i in 0..Self::INVENTORY_SIZE {
            if !items[i].is_empty() || disabled[i] {
                count += 1;
            }
        }
        count
    }
}

impl RecipeInputInventory for CrafterBlockEntity {
    fn get_width(&self) -> usize {
        3
    }

    fn get_height(&self) -> usize {
        3
    }
}

impl Inventory for CrafterBlockEntity {
    fn size(&self) -> usize {
        Self::INVENTORY_SIZE
    }

    fn is_empty(&self) -> bool {
        let items = self
            .items
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        items.iter().all(ItemStack::is_empty)
    }

    fn get_stack(&self, slot: usize) -> ItemStack {
        let items = self
            .items
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        items[slot].clone()
    }

    fn all_stacks(&self, test: &mut dyn FnMut(&ItemStack) -> bool) -> bool {
        self.items
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .all(test)
    }

    // Vanilla `CrafterBlockEntity` overrides `isEmpty` and `getItem`, which don't unpack the loot.
    fn remove_stack(&self, slot: usize) -> ItemStack {
        self.loot.unpack_on_access(self);
        let mut items = self
            .items
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let removed = std::mem::replace(&mut items[slot], ItemStack::EMPTY.clone());
        self.mark_dirty();
        removed
    }

    fn remove_stack_specific(&self, slot: usize, amount: u8) -> ItemStack {
        self.loot.unpack_on_access(self);
        let mut items = self
            .items
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let res = if !items[slot].is_empty() && amount > 0 {
            items[slot].split(amount)
        } else {
            ItemStack::EMPTY.clone()
        };
        self.mark_dirty();
        res
    }

    fn set_stack(&self, slot: usize, stack: ItemStack) {
        self.loot.unpack_on_access(self);
        if self.is_slot_disabled(slot) {
            self.set_slot_state(slot, true);
        }
        let mut items = self
            .items
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        items[slot] = stack;
        self.mark_dirty();
    }

    fn update_stack(&self, slot: usize, update: &mut dyn FnMut(&mut ItemStack) -> bool) -> bool {
        self.loot.unpack_on_access(self);
        let changed = puffkin_inventory::update_locked_stack(&self.items, slot, update);
        // Like `set_stack`, a write re-enables the slot.
        if changed && self.is_slot_disabled(slot) {
            // `set_slot_state` refuses a filled slot, and the update already filled it.
            self.disabled_slots
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner)[slot] = false;
            self.mark_dirty();
        }
        changed
    }

    /// Vanilla `CrafterBlockEntity.canPlaceItem`: hoppers spread items, a slot only takes more while
    /// no later slot is empty or holds fewer of the same item.
    fn is_valid_slot_for(&self, slot: usize, _stack: &ItemStack) -> bool {
        if slot >= Self::INVENTORY_SIZE || self.is_slot_disabled(slot) {
            return false;
        }
        let items = self
            .items
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let existing = &items[slot];
        let count = existing.item_count;
        if count >= existing.get_max_stack_size() {
            return false;
        }
        if existing.is_empty() {
            return true;
        }
        let disabled = self
            .disabled_slots
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for other_slot in (slot + 1)..Self::INVENTORY_SIZE {
            if !disabled[other_slot] {
                let other = &items[other_slot];
                if other.is_empty()
                    || (other.item_count < count && other.are_items_and_components_equal(existing))
                {
                    return false;
                }
            }
        }
        true
    }

    fn mark_dirty(&self) {
        self.changes.mark_changed();
    }

    fn slot_rules(&self, slot: usize) -> Option<(&SlotRules, usize)> {
        Some((&self.metadata.slot_rules, slot))
    }

    fn change_count(&self) -> Option<u32> {
        Some(self.changes.count())
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

impl Clearable for CrafterBlockEntity {
    fn clear(&self) {
        let mut items = self
            .items
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        items.fill_with(|| ItemStack::EMPTY.clone());
        self.mark_dirty();
    }
}

impl PropertyDelegate for CrafterBlockEntity {
    fn get_property(&self, index: i32) -> i32 {
        if index == Self::DATA_TRIGGERED {
            i32::from(self.is_triggered())
        } else if (0..Self::INVENTORY_SIZE as i32).contains(&index) {
            if self.is_slot_disabled(index as usize) {
                Self::SLOT_DISABLED
            } else {
                Self::SLOT_ENABLED
            }
        } else {
            0
        }
    }

    fn set_property(&self, index: i32, value: i32) {
        if index == Self::DATA_TRIGGERED {
            self.set_triggered(value != 0);
        } else if (0..Self::INVENTORY_SIZE as i32).contains(&index) {
            self.set_slot_state(index as usize, value == Self::SLOT_ENABLED);
        }
    }

    fn get_properties_size(&self) -> i32 {
        Self::NUM_DATA
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use puffkin_data::item::Item;

    /// Vanilla spreads hopper input: only the last slot with the fewest items takes more.
    #[test]
    fn hoppers_fill_the_smallest_later_stack() {
        let crafter = CrafterBlockEntity::new(BlockPos::new(0, 0, 0));
        for slot in 0..CrafterBlockEntity::INVENTORY_SIZE {
            let count = if slot == 4 { 1 } else { 2 };
            crafter.set_stack(slot, ItemStack::new(count, &Item::DIAMOND));
        }
        let diamond = ItemStack::new(1, &Item::DIAMOND);
        let accepting: Vec<_> = (0..CrafterBlockEntity::INVENTORY_SIZE)
            .filter(|&slot| crafter.is_valid_slot_for(slot, &diamond))
            .collect();
        assert_eq!(
            accepting,
            (4..CrafterBlockEntity::INVENTORY_SIZE).collect::<Vec<_>>()
        );

        // A disabled slot doesn't count as the smaller one.
        crafter
            .disabled_slots
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)[4] = true;
        assert!(crafter.is_valid_slot_for(0, &diamond));
        assert!(!crafter.is_valid_slot_for(4, &diamond));
    }

    #[test]
    fn crafter_property_delegate_and_slot_distribution() {
        let crafter = CrafterBlockEntity::new(BlockPos::new(0, 64, 0));
        assert_eq!(crafter.get_properties_size(), 10);
        assert_eq!(crafter.get_property(0), CrafterBlockEntity::SLOT_ENABLED);

        crafter.set_slot_state(1, false);
        assert_eq!(crafter.get_property(1), CrafterBlockEntity::SLOT_DISABLED);
        assert!(!crafter.is_valid_slot_for(1, &ItemStack::new(1, &Item::OAK_LOG)));

        // Once slot 0 has 1 log and slot 2 is empty and enabled, hopper placement
        // skips slot 0 so items spread across enabled slots like vanilla CrafterBlockEntity.canPlaceItem.
        let log = ItemStack::new(1, &Item::OAK_LOG);
        crafter.set_stack(0, log.clone());
        assert!(!crafter.is_valid_slot_for(0, &log));
        assert!(crafter.is_valid_slot_for(2, &log));
    }
}
