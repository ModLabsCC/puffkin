//! Mobs plugins set up before they spawn.

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
};

use pumpkin_core::entity::EntityBase;
use pumpkin_data::data_component_impl::EquipmentSlot;
use pumpkin_nbt::{compound::NbtCompound, tag::NbtTag};
use soulshale_abi::{
    ItemStack, Key,
    entities::{AttributeValue, prop},
};
use soulshale_plugin_host::api::{self, Caller, Error, Result};

use crate::{
    entities::{attribute_value, living, property, set_property},
    registry,
    server::GameServer,
    values,
};

/// As the interface numbers them.
const SLOTS: [EquipmentSlot; 8] = [
    EquipmentSlot::MAIN_HAND,
    EquipmentSlot::OFF_HAND,
    EquipmentSlot::FEET,
    EquipmentSlot::LEGS,
    EquipmentSlot::CHEST,
    EquipmentSlot::HEAD,
    EquipmentSlot::BODY,
    EquipmentSlot::SADDLE,
];

/// What a spawn sets anew.
const PLACE: [&str; 3] = ["UUID", "Pos", "Rotation"];

type Mob = Arc<dyn EntityBase>;

#[derive(Default)]
pub struct Drafts {
    last: AtomicU64,
    mobs: Mutex<HashMap<u64, Mob>>,
}

impl Drafts {
    fn lock(&self) -> MutexGuard<'_, HashMap<u64, Mob>> {
        self.mobs.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Keeps `mob` until [`Self::take`]. The handle is never 0.
    pub fn add(&self, mob: Mob) -> u64 {
        let handle = self.last.fetch_add(1, Relaxed) + 1;
        self.lock().insert(handle, mob);
        handle
    }

    pub fn take(&self, handle: u64) -> Option<Mob> {
        self.lock().remove(&handle)
    }

    fn get(&self, handle: u64) -> Result<Mob> {
        self.lock()
            .get(&handle)
            .cloned()
            .ok_or_else(|| Error::not_found("no such prepared mob"))
    }
}

fn slot(index: u32) -> Result<EquipmentSlot> {
    SLOTS
        .get(index as usize)
        .cloned()
        .ok_or_else(|| Error::invalid("no such slot"))
}

impl api::EntitiesGlobal for GameServer {
    fn discard_prepared(&self, _: &Caller<'_>, draft: u64) -> Result<()> {
        self.drafts.take(draft);
        Ok(())
    }

    fn prepared_property(&self, _: &Caller<'_>, draft: u64, prop: u32) -> Result<f64> {
        let mob = self.drafts.get(draft)?;
        if prop == prop::SAVED {
            return Ok(1.0);
        }
        values::as_float(&property(mob.as_ref(), prop)?)
    }

    fn set_prepared_property(
        &self,
        _: &Caller<'_>,
        draft: u64,
        prop: u32,
        value: f64,
    ) -> Result<()> {
        let value = match prop {
            prop::HEALTH => values::float(value),
            _ => values::boolean(value != 0.0),
        };
        set_property(self.drafts.get(draft)?.as_ref(), prop, &value)
    }

    fn prepared_attribute(
        &self,
        _: &Caller<'_>,
        draft: u64,
        attribute: Key,
    ) -> Result<AttributeValue> {
        attribute_value(self.drafts.get(draft)?.as_ref(), attribute)
    }

    fn set_prepared_base(
        &self,
        _: &Caller<'_>,
        draft: u64,
        attribute: Key,
        base: f64,
    ) -> Result<()> {
        living(self.drafts.get(draft)?.as_ref())?
            .set_attribute_base(registry::attribute(attribute)?, base);
        Ok(())
    }

    fn prepared_slot(&self, _: &Caller<'_>, draft: u64, index: u32) -> Result<ItemStack> {
        let stack = living(self.drafts.get(draft)?.as_ref())?
            .entity_equipment
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&slot(index)?);
        Ok(self.stacks.add(stack))
    }

    fn set_prepared_slot(
        &self,
        _: &Caller<'_>,
        draft: u64,
        index: u32,
        stack: ItemStack,
    ) -> Result<()> {
        let stack = self.stacks.get(stack)?;
        living(self.drafts.get(draft)?.as_ref())?
            .entity_equipment
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .put(&slot(index)?, stack);
        Ok(())
    }

    fn prepared_data(&self, _: &Caller<'_>, draft: u64) -> Result<String> {
        let mut nbt = NbtCompound::new();
        self.drafts.get(draft)?.write_nbt(&mut nbt);
        for key in PLACE {
            nbt.child_tags.remove(key);
        }
        Ok(NbtTag::Compound(nbt).to_string())
    }
}
