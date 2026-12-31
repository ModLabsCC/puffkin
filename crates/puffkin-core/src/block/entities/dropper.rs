use crate::block::entities::BlockEntity;
use crate::block::entities::BlockEntityChanges;
use puffkin_data::BlockDirection;
use puffkin_data::item_stack::ItemStack;
use puffkin_inventory::slot_rules::SlotRules;
use puffkin_inventory::{Clearable, Inventory, sync_write_items_to_nbt};
use puffkin_nbt::compound::NbtCompound;
use puffkin_util::math::position::BlockPos;
use puffkin_util::random::RandomSource;
use std::any::Any;
use std::array::from_fn;
use std::sync::Arc;
use std::sync::{RwLock, Weak};

use super::pending_loot::PendingLoot;
use crate::world::World;
use crate::world::loot::ContainerLoot;

pub struct DropperBlockEntity {
    pub position: BlockPos,
    pub items: RwLock<[ItemStack; Self::INVENTORY_SIZE]>,
    pub changes: BlockEntityChanges,
    pub metadata: super::ContainerMetadata,
    loot: PendingLoot,
}

impl BlockEntity for DropperBlockEntity {
    fn write_nbt(&self, nbt: &mut NbtCompound) {
        if !self.loot.write_nbt(nbt) {
            self.write_inventory_nbt(nbt, true);
        }
        self.metadata.write_nbt(nbt);
    }

    fn from_nbt(nbt: &puffkin_nbt::compound::NbtCompound, position: BlockPos) -> Self
    where
        Self: Sized,
    {
        let mut dropper = Self {
            position,
            items: RwLock::new(from_fn(|_| ItemStack::EMPTY.clone())),
            changes: BlockEntityChanges::new(),
            metadata: super::ContainerMetadata::from_nbt(nbt),
            loot: PendingLoot::from_nbt(nbt),
        };

        if !dropper.has_loot_table() {
            puffkin_inventory::sync_read_items_from_nbt(
                nbt,
                dropper
                    .items
                    .get_mut()
                    .unwrap_or_else(std::sync::PoisonError::into_inner),
            );
        }

        dropper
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

    fn collect_item_components(&self, stack: &mut ItemStack) {
        self.metadata.collect_name_only(stack);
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

    fn get_custom_name(&self) -> Option<puffkin_util::text::TextComponent> {
        self.metadata.get_custom_name()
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
        Some(crate::block::entities::bedrock::build_container_actor(
            "Dropper",
            self.position,
            None,
        ))
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl DropperBlockEntity {
    pub const INVENTORY_SIZE: usize = 9;
    pub const ID: &'static str = "minecraft:dropper";

    #[must_use]
    pub fn new(position: BlockPos) -> Self {
        Self {
            position,
            items: RwLock::new(from_fn(|_| ItemStack::EMPTY.clone())),
            changes: BlockEntityChanges::new(),
            metadata: super::ContainerMetadata::default(),
            loot: PendingLoot::default(),
        }
    }

    /// Any slot with an item that may leave through `face`.
    pub fn get_random_slot(
        &self,
        random: &RandomSource,
        face: BlockDirection,
    ) -> Option<(usize, ItemStack)> {
        self.loot.unpack_on_access(self);
        let items = self
            .items
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut selected = None;
        let mut replace_odds = 1;
        for (i, stack) in items.iter().enumerate() {
            if stack.is_empty() || self.metadata.slot_rules.hold_back(i, stack, face) {
                continue;
            }
            if random.next_bounded_i32(replace_odds) == 0 {
                selected = Some((i, stack.clone()));
            }
            replace_odds += 1;
        }
        selected
    }
}

impl Inventory for DropperBlockEntity {
    fn size(&self) -> usize {
        Self::INVENTORY_SIZE
    }

    fn is_empty(&self) -> bool {
        self.loot.unpack_on_access(self);
        let items = self
            .items
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        items.iter().all(ItemStack::is_empty)
    }

    fn get_stack(&self, slot: usize) -> ItemStack {
        self.loot.unpack_on_access(self);
        let items = self
            .items
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        items[slot].clone()
    }

    fn all_stacks(&self, test: &mut dyn FnMut(&ItemStack) -> bool) -> bool {
        self.loot.unpack_on_access(self);
        self.items
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .all(test)
    }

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
        let mut items = self
            .items
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        items[slot] = stack;
        self.mark_dirty();
    }

    fn update_stack(&self, slot: usize, update: &mut dyn FnMut(&mut ItemStack) -> bool) -> bool {
        self.loot.unpack_on_access(self);
        puffkin_inventory::update_locked_stack(&self.items, slot, update)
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

impl Clearable for DropperBlockEntity {
    fn clear(&self) {
        let mut items = self
            .items
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        items.fill_with(|| ItemStack::EMPTY.clone());
        self.mark_dirty();
    }
}
