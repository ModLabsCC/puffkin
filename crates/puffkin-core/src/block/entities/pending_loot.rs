use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock, Weak};

use puffkin_data::data_component_impl::ContainerLootImpl;
use puffkin_data::item_stack::ItemStack;
use puffkin_nbt::compound::NbtCompound;

use super::BlockEntity;
use crate::block::common::chests::unpack_loot_table;
use crate::world::World;
use crate::world::loot::{ContainerLoot, unpack_loot_into_slots};

/// The loot table of vanilla's `RandomizableContainer`, which fills the container on first use.
#[derive(Default)]
pub struct PendingLoot {
    table: Mutex<Option<String>>,
    seed: AtomicI64,
    world: RwLock<Weak<World>>,
}

impl PendingLoot {
    /// Vanilla `tryLoadLootTable`.
    pub(super) fn from_nbt(nbt: &NbtCompound) -> Self {
        Self {
            table: Mutex::new(super::read_id(nbt, "LootTable")),
            seed: AtomicI64::new(nbt.get_long("LootTableSeed").unwrap_or(0)),
            world: RwLock::default(),
        }
    }

    /// Vanilla `trySaveLootTable`: `false` when the items have to be saved instead.
    pub(super) fn write_nbt(&self, nbt: &mut NbtCompound) -> bool {
        let Some(table) = self.key() else {
            return false;
        };
        nbt.put_string("LootTable", table);
        let seed = self.seed.load(Ordering::Relaxed);
        if seed != 0 {
            nbt.put_long("LootTableSeed", seed);
        }
        true
    }

    pub(super) fn world(&self) -> Option<Arc<World>> {
        self.world
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .upgrade()
    }

    pub(super) fn set_world(&self, world: Weak<World>) {
        *self.world.write().unwrap_or_else(PoisonError::into_inner) = world;
    }

    pub(super) fn key(&self) -> Option<String> {
        self.table
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub(super) fn is_pending(&self) -> bool {
        self.table
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
    }

    pub(super) fn apply_item_components(&self, stack: &ItemStack) {
        if let Some(loot) = stack.get_data_component::<ContainerLootImpl>() {
            self.seed.store(loot.seed, Ordering::Relaxed);
            *self.table.lock().unwrap_or_else(PoisonError::into_inner) =
                Some(loot.loot_table.clone());
        }
    }

    pub(super) fn collect_item_components(&self, stack: &mut ItemStack) {
        if let Some(loot_table) = self.key() {
            stack.set_data_component(ContainerLootImpl {
                loot_table,
                seed: self.seed.load(Ordering::Relaxed),
            });
        }
    }

    /// Returns whether loot was pending.
    pub(super) fn unpack_into<const N: usize>(
        &self,
        items: &RwLock<[ItemStack; N]>,
        generate: &mut dyn FnMut(String, i64) -> ContainerLoot,
    ) -> bool {
        let seed = self.seed.load(Ordering::Relaxed);
        unpack_loot_into_slots(&self.table, seed, items, generate).is_some()
    }

    /// Vanilla `unpackLootTable(null)`, which every access to the slots starts with.
    pub(super) fn unpack_on_access(&self, owner: &dyn BlockEntity) {
        if !self.is_pending() {
            return;
        }
        let world = self
            .world
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .upgrade();
        if let Some(world) = world {
            unpack_loot_table(&world, owner, None);
        }
    }
}
