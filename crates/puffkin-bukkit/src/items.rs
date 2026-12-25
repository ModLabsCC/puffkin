//! The item stacks plugins hold, as handles.

use std::{
    collections::HashMap,
    sync::{
        Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
};

use puffkin_data::{
    data_component::DataComponent,
    data_component_impl::{CustomDataImpl, read_data},
    item::Item,
    item_stack::ItemStack,
};
use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};
use puffkin_util::random::RandomSource;
use soulshale_abi::{DataValue, ItemStack as Handle, Key, Str, item_stack, key};
use soulshale_plugin_host::api::{self, Caller, Error, Result};

use crate::{
    convert,
    data_values::{self, STACK_ROOT},
    server::GameServer,
};

/// Stacks live here until the plugin releases their handle.
pub struct Stacks {
    next: AtomicU64,
    stacks: Mutex<HashMap<Handle, ItemStack>>,
}

impl Default for Stacks {
    fn default() -> Self {
        Self {
            next: AtomicU64::new(item_stack::EMPTY + 1),
            stacks: Mutex::default(),
        }
    }
}

impl Stacks {
    fn lock(&self) -> MutexGuard<'_, HashMap<Handle, ItemStack>> {
        self.stacks.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A new handle for `stack`; the empty stack needs none.
    pub fn add(&self, stack: ItemStack) -> Handle {
        if stack.is_empty() {
            return item_stack::EMPTY;
        }
        let handle = self.next.fetch_add(1, Ordering::Relaxed);
        self.lock().insert(handle, stack);
        handle
    }

    pub fn get(&self, handle: Handle) -> Result<ItemStack> {
        self.with(handle, Clone::clone)
    }

    pub fn with<R>(&self, handle: Handle, read: impl FnOnce(&ItemStack) -> R) -> Result<R> {
        if handle == item_stack::EMPTY {
            return Ok(read(ItemStack::EMPTY));
        }
        self.lock()
            .get(&handle)
            .map(read)
            .ok_or_else(|| Error::not_found("no such item stack"))
    }

    pub fn change<R>(
        &self,
        handle: Handle,
        change: impl FnOnce(&mut ItemStack) -> Result<R>,
    ) -> Result<R> {
        self.lock()
            .get_mut(&handle)
            .ok_or_else(|| Error::not_found("no such item stack"))
            .and_then(change)
    }

    pub fn release(&self, handle: Handle) {
        self.lock().remove(&handle);
    }
}

pub fn item(kind: Key) -> Result<&'static Item> {
    Item::from_registry_key(convert::short_name(kind)?)
        .ok_or_else(|| Error::not_found("no such item"))
}

/// The server's stacks count in a byte.
pub fn count(count: u32) -> u8 {
    u8::try_from(count).unwrap_or(u8::MAX)
}

fn component(name: &str) -> Result<DataComponent> {
    DataComponent::try_from_name(&convert::qualified(name))
        .ok_or_else(|| Error::invalid("no such data component"))
}

pub fn from_nbt(nbt: &NbtCompound) -> Result<ItemStack> {
    if nbt.is_empty() {
        return Ok(ItemStack::EMPTY.clone());
    }
    ItemStack::read_item_stack(nbt).ok_or_else(|| Error::invalid("not an item stack"))
}

/// A stack as a tag: its compound, or only its item.
pub fn from_tag(tag: &NbtTag) -> Result<ItemStack> {
    match tag {
        NbtTag::Compound(nbt) => from_nbt(nbt),
        NbtTag::String(name) => Ok(ItemStack::new(1, item(convert::key(name)?)?)),
        _ => Err(Error::invalid("not an item stack")),
    }
}

/// The stack as SNBT, empty for an empty one.
pub fn text(stack: &ItemStack) -> String {
    if stack.is_empty() {
        return String::new();
    }
    stack.to_nbt().unwrap_or_default().to_string()
}

/// The stacks as an SNBT list, without the empty ones.
pub fn list_text<'a>(stacks: impl IntoIterator<Item = &'a ItemStack>) -> String {
    let stacks: Vec<_> = stacks
        .into_iter()
        .filter(|stack| !stack.is_empty())
        .map(text)
        .collect();
    format!("[{}]", stacks.join(","))
}

/// The stacks of an SNBT list. What is none is left out.
pub fn list(text: &str) -> Vec<ItemStack> {
    let Ok(NbtTag::List(stacks)) = convert::snbt(text) else {
        return Vec::new();
    };
    stacks
        .iter()
        .filter_map(|stack| match stack {
            NbtTag::Compound(stack) => from_nbt(stack).ok(),
            _ => None,
        })
        .filter(|stack| !stack.is_empty())
        .collect()
}

/// Changes the component data plugins share (`custom_data`), leaving it out when empty.
fn change_custom_data(stack: &mut ItemStack, change: impl FnOnce(&mut NbtCompound)) {
    let mut data = stack.custom_data_compound().cloned().unwrap_or_default();
    change(&mut data);
    if data.is_empty() {
        reset(stack, DataComponent::CustomData);
    } else {
        stack.set_data_component(CustomDataImpl { data });
    }
}

fn reset(stack: &mut ItemStack, id: DataComponent) {
    stack.patch.retain(|(patched, _)| *patched != id);
}

impl api::ItemsGlobal for GameServer {
    fn create(&self, _: &Caller<'_>, kind: Key, amount: u32) -> Result<Handle> {
        Ok(self.stacks.add(ItemStack::new(count(amount), item(kind)?)))
    }

    fn from_snbt(&self, _: &Caller<'_>, snbt: &str) -> Result<Handle> {
        Ok(self.stacks.add(from_nbt(&convert::snbt_compound(snbt)?)?))
    }

    fn to_snbt(&self, _: &Caller<'_>, stack: Handle) -> Result<String> {
        self.stacks.with(stack, |stack| {
            stack.to_nbt().unwrap_or_default().to_string()
        })
    }

    fn from_nbt(&self, _: &Caller<'_>, nbt: &[u8]) -> Result<Handle> {
        Ok(self.stacks.add(from_nbt(&convert::nbt(nbt)?)?))
    }

    fn to_nbt(&self, _: &Caller<'_>, stack: Handle) -> Result<Vec<u8>> {
        self.stacks.with(stack, |stack| {
            convert::nbt_bytes(stack.to_nbt().unwrap_or_default())
        })
    }

    fn copy(&self, _: &Caller<'_>, stack: Handle) -> Result<Handle> {
        Ok(self.stacks.add(self.stacks.get(stack)?))
    }

    fn release(&self, _: &Caller<'_>, stack: Handle) -> Result<()> {
        self.stacks.release(stack);
        Ok(())
    }

    fn kind(&self, _: &Caller<'_>, stack: Handle) -> Result<Key> {
        self.stacks.with(stack, |stack| {
            if stack.is_empty() {
                Ok(key::NONE)
            } else {
                convert::key(stack.item.registry_key)
            }
        })?
    }

    fn count(&self, _: &Caller<'_>, stack: Handle) -> Result<u32> {
        self.stacks.with(stack, |stack| u32::from(stack.item_count))
    }

    fn set_count(&self, _: &Caller<'_>, stack: Handle, amount: u32) -> Result<()> {
        self.stacks.change(stack, |stack| {
            stack.set_count(count(amount));
            Ok(())
        })
    }

    fn same(&self, _: &Caller<'_>, a: Handle, b: Handle) -> Result<bool> {
        let a = self.stacks.get(a)?;
        self.stacks.with(b, |b| a.are_items_and_components_equal(b))
    }

    fn component(&self, _: &Caller<'_>, stack: Handle, name: &str) -> Result<String> {
        let id = component(name)?;
        self.stacks.with(stack, |stack| {
            stack
                .get_data_component_by_id(id)
                .map(|component| component.write_data().to_string())
                .ok_or_else(|| Error::not_found("the stack has no such component"))
        })?
    }

    fn set_component(&self, _: &Caller<'_>, stack: Handle, name: &str, snbt: &str) -> Result<()> {
        let id = component(name)?;
        let value = if snbt.is_empty() {
            None
        } else {
            let value = read_data(id, &convert::snbt(snbt)?);
            Some(value.ok_or_else(|| Error::invalid("not a value of the component"))?)
        };
        self.stacks.change(stack, |stack| {
            reset(stack, id);
            if value.is_some() || stack.has_data_component(id) {
                stack.patch.push((id, value));
            }
            Ok(())
        })
    }

    fn reset_component(&self, _: &Caller<'_>, stack: Handle, name: &str) -> Result<()> {
        let id = component(name)?;
        self.stacks.change(stack, |stack| {
            reset(stack, id);
            Ok(())
        })
    }

    fn components(&self, _: &Caller<'_>, stack: Handle) -> Result<Vec<u8>> {
        self.stacks.with(stack, |stack| {
            let components = stack
                .to_nbt()
                .and_then(|nbt| nbt.get_compound("components").cloned());
            convert::nbt_bytes(components.unwrap_or_default())
        })
    }

    fn set_components(&self, _: &Caller<'_>, stack: Handle, nbt: &[u8]) -> Result<()> {
        let components = convert::nbt(nbt)?;
        self.stacks.change(stack, |stack| {
            let mut whole = NbtCompound::new();
            whole.put_string(
                "id",
                convert::qualified(stack.item.registry_key).into_owned(),
            );
            whole.put_compound("components", components);
            stack.patch = from_nbt(&whole)?.patch;
            Ok(())
        })
    }

    fn data(
        &self,
        _: &Caller<'_>,
        stack: Handle,
        key: &str,
        out: &mut dyn FnMut(&DataValue),
    ) -> Result<()> {
        let data = self
            .stacks
            .with(stack, |stack| stack.custom_data_compound().cloned())?;
        data_values::get(data.as_ref(), STACK_ROOT, key, out)
    }

    fn set_data(&self, _: &Caller<'_>, stack: Handle, key: &str, value: &DataValue) -> Result<()> {
        let value = data_values::read(value)?;
        self.stacks.change(stack, |stack| {
            change_custom_data(stack, |data| {
                data_values::set(data, STACK_ROOT, key, Some(value));
            });
            Ok(())
        })
    }

    fn remove_data(&self, _: &Caller<'_>, stack: Handle, key: &str) -> Result<()> {
        self.stacks.change(stack, |stack| {
            change_custom_data(stack, |data| data_values::set(data, STACK_ROOT, key, None));
            Ok(())
        })
    }

    fn data_keys(&self, _: &Caller<'_>, stack: Handle, out: &mut dyn FnMut(&Str)) -> Result<()> {
        let data = self
            .stacks
            .with(stack, |stack| stack.custom_data_compound().cloned())?;
        data_values::keys(data.as_ref(), STACK_ROOT, out);
        Ok(())
    }

    fn damage_item(
        &self,
        _: &Caller<'_>,
        stack: Handle,
        amount: i32,
        infinite: bool,
    ) -> Result<Handle> {
        let mut stack = self.stacks.get(stack)?;
        if !infinite {
            // A broken stack is the result too
            let _ = stack.damage_item(amount, &RandomSource::default());
        }
        Ok(self.stacks.add(stack))
    }

    fn fuel_ticks(&self, _: &Caller<'_>, stack: Handle) -> Result<i32> {
        use puffkin_data::data_component_impl::CookingFuelImpl;
        self.stacks.with(stack, |stack| {
            stack
                .get_data_component::<CookingFuelImpl>()
                .map_or(0, |fuel| i32::from(fuel.get_burn_ticks(false)))
        })
    }
}
