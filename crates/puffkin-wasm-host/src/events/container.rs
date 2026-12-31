//! The world and the items of the events of furnaces, brewing stands, hoppers and drags.

use std::sync::Arc;

use puffkin_core::{
    plugin::{
        QueuedEvent,
        block::brewing_start::BrewingStartEvent,
        inventory::{
            BrewEvent, BrewingStandFuelEvent, FurnaceBurnEvent, FurnaceExtractEvent,
            FurnaceSmeltEvent, FurnaceStartSmeltEvent, HopperInventorySearchEvent,
            InventoryDragEvent, InventoryMoveItemEvent, InventoryPickupItemEvent,
        },
    },
    world::World,
};
use puffkin_data::item_stack::ItemStack;
use tokio::sync::Mutex;
use wasmtime::component::Resource;

use super::{SharedEvent, lock_event};
use crate::{
    puffkin::plugin::{
        event::{ContainerDetails, DragDetails, DragKind, DraggedSlot},
        item_stack::ItemStack as ItemStackHandle,
    },
    state::PluginHostState,
};

struct Details {
    world: Arc<World>,
    items: Vec<ItemStack>,
    results: Vec<ItemStack>,
}

fn details(event: &QueuedEvent) -> Option<Details> {
    let (world, items, results) = if let Some(event) = event.read::<FurnaceSmeltEvent>() {
        (
            &event.world,
            vec![event.source.clone()],
            vec![event.result.clone()],
        )
    } else if let Some(event) = event.read::<FurnaceStartSmeltEvent>() {
        (&event.world, vec![event.source.clone()], Vec::new())
    } else if let Some(event) = event.read::<FurnaceBurnEvent>() {
        (&event.world, vec![event.fuel.clone()], Vec::new())
    } else if let Some(event) = event.read::<FurnaceExtractEvent>() {
        let items = vec![event.item.clone()];
        return Some(Details {
            world: event.player.world(),
            items,
            results: Vec::new(),
        });
    } else if let Some(event) = event.read::<BrewEvent>() {
        (
            &event.world,
            with_ingredient(&event.bottles, &event.ingredient),
            event.results.to_vec(),
        )
    } else if let Some(event) = event.read::<BrewingStartEvent>() {
        (
            &event.world,
            with_ingredient(&event.bottles, &event.ingredient),
            Vec::new(),
        )
    } else if let Some(event) = event.read::<BrewingStandFuelEvent>() {
        (&event.world, vec![event.fuel.clone()], Vec::new())
    } else if let Some(event) = event.read::<HopperInventorySearchEvent>() {
        (&event.world, Vec::new(), Vec::new())
    } else if let Some(event) = event.read::<InventoryMoveItemEvent>() {
        (&event.world, vec![event.item.clone()], Vec::new())
    } else {
        let event = event.read::<InventoryPickupItemEvent>()?;
        (&event.world, vec![event.item.clone()], Vec::new())
    };
    Some(Details {
        world: world.clone(),
        items,
        results,
    })
}

fn with_ingredient(bottles: &[ItemStack], ingredient: &ItemStack) -> Vec<ItemStack> {
    bottles.iter().chain([ingredient]).cloned().collect()
}

/// The stacks that `set-container-results` changes.
fn results(event: &mut QueuedEvent) -> Option<&mut [ItemStack]> {
    if event.read::<FurnaceSmeltEvent>().is_some() {
        let event = event.write::<FurnaceSmeltEvent>()?;
        return Some(std::slice::from_mut(&mut event.result));
    }
    Some(&mut event.write::<BrewEvent>()?.results)
}

impl PluginHostState {
    pub(super) fn details_of_container(
        &mut self,
        event: &SharedEvent,
    ) -> wasmtime::Result<Option<ContainerDetails>> {
        let Some(details) = lock_event(event).as_ref().and_then(details) else {
            return Ok(None);
        };
        Ok(Some(ContainerDetails {
            target_world: self.add(details.world)?,
            items: self.add_stacks(details.items)?,
            results: self.add_stacks(details.results)?,
        }))
    }

    pub(super) fn details_of_drag(
        &mut self,
        event: &SharedEvent,
    ) -> wasmtime::Result<Result<Option<DragDetails>, ()>> {
        let (button, result) = {
            let event = lock_event(event);
            let Some(event) = event
                .as_ref()
                .and_then(QueuedEvent::read::<InventoryDragEvent>)
            else {
                return Ok(Err(()));
            };
            (event.button, event.result.clone())
        };
        let Some(result) = result else {
            return Ok(Ok(None));
        };
        let mut slots = Vec::with_capacity(result.slots.len());
        for (slot, stack) in result.slots {
            slots.push(DraggedSlot {
                slot: slot as u32,
                item: self.add(Arc::new(Mutex::new(stack)))?,
            });
        }
        Ok(Ok(Some(DragDetails {
            kind: match (button >> 2) & 3 {
                0 => DragKind::Split,
                1 => DragKind::OneEach,
                _ => DragKind::Clone,
            },
            slots,
            cursor: self.add_stack(result.cursor)?,
        })))
    }

    fn add_stack(
        &mut self,
        stack: ItemStack,
    ) -> wasmtime::Result<Option<Resource<ItemStackHandle>>> {
        let stack = (!stack.is_empty()).then(|| Arc::new(Mutex::new(stack)));
        stack.map(|stack| self.add(stack)).transpose()
    }

    fn add_stacks(
        &mut self,
        stacks: Vec<ItemStack>,
    ) -> wasmtime::Result<Vec<Option<Resource<ItemStackHandle>>>> {
        stacks
            .into_iter()
            .map(|stack| self.add_stack(stack))
            .collect()
    }

    pub(super) fn change_container_results(
        &mut self,
        event: &SharedEvent,
        stacks: Vec<Option<Resource<ItemStackHandle>>>,
    ) -> wasmtime::Result<Result<(), String>> {
        let mut changed = Vec::with_capacity(stacks.len());
        for stack in stacks {
            changed.push(match stack {
                Some(stack) => self.take(stack)?.try_lock().map_or_else(
                    |_| Err("the item stack is in use".to_owned()),
                    // Copied for a fresh uid, the plugin can have the stack from anywhere.
                    |stack| Ok(stack.copy_with_count(stack.item_count)),
                ),
                None => Ok(ItemStack::EMPTY.clone()),
            });
        }
        let changed = match changed.into_iter().collect::<Result<Vec<_>, _>>() {
            Ok(changed) => changed,
            Err(error) => return Ok(Err(error)),
        };
        if let Some(stack) = changed
            .iter()
            .find(|stack| !stack.is_empty() && stack.item_count > stack.get_max_stack_size())
        {
            return Ok(Err(format!(
                "a stack of {} holds {} at most",
                stack.item.full_name(),
                stack.get_max_stack_size()
            )));
        }
        let mut event = lock_event(event);
        let Some(results) = event.as_mut().and_then(results) else {
            return Ok(Err(
                "the event is over, has no results or cannot be changed by this handler".to_owned(),
            ));
        };
        if results.len() != changed.len() {
            return Ok(Err(format!(
                "the event has {} results and not {}",
                results.len(),
                changed.len()
            )));
        }
        results.clone_from_slice(&changed);
        Ok(Ok(()))
    }
}
