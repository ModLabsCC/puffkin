//! Containers of plugins, such as machines with slots.

use std::sync::Arc;

use puffkin_core::custom_container::{
    ContainerAction as Action, ContainerEvent as Event, ContainerEvents as Events, ContainerHolder,
    ContainerKind as Kind, ContainerListener, ContainerPlace, ContainerRecipe as Recipe,
    CustomContainer, RecipePart, SlotKind, SlotRole as Role, Work,
};
use puffkin_core::plugin::{EventPriority, Payload, QueuedEvent};
use puffkin_data::item_stack::ItemStack;
use puffkin_data::screen::WindowType;
use puffkin_protocol::codec::recipe::OwnedRecipeIngredient;
use puffkin_util::text::TextComponent;
use tokio::sync::Mutex;
use wasmtime::component::{Accessor, HasSelf, Resource};

use crate::{
    AccessorExt,
    block_entity::{check_items, to_faces},
    common::{WitNbtTree, from_wit_nbt_tree, to_wit_nbt_tree},
    events::{
        SharedEvent, from_wasm_block_position as to_block_pos, lock_event,
        to_wasm_block_position as to_wit_block_pos,
    },
    gui::from_wit_screen,
    puffkin::plugin::{
        common::BlockPos as WitBlockPos,
        containers::{
            ContainerAction, ContainerChange, ContainerChanges, ContainerEvent, ContainerEvents,
            ContainerKind, ContainerOutput, ContainerRecipe, ContainerResult, ContainerSlot,
            ContainerStart, ContainerWork, Host, HostContainerKind, HostContainerKindWithStore,
            HostPlacedContainer, HostPlacedContainerWithStore, PlacedContainer, SlotRole,
        },
        entity::Entity as WitEntity,
        inventory::Inventory as WitInventory,
        item_stack::ItemStack as WitItemStack,
        player::Player as WitPlayer,
        recipe::Ingredient,
        screens::Screen,
        text::TextComponent as WitTextComponent,
        world::World as WitWorld,
    },
    recipe::{ingredient_items, read_input},
    run_blocking,
    state::{InventoryProvider, PluginHostState},
};

const NO_RECIPE: &str = "the event is over, or it is not about a recipe";

/// What a plugin says about a kind until it registers it.
pub struct KindBuilder {
    name: String,
    title: TextComponent,
    screen: WindowType,
    slots: Vec<(usize, SlotKind)>,
    recipes: Vec<Recipe>,
    fuels: Vec<(OwnedRecipeIngredient, u32)>,
    listener: Option<(u32, ContainerEvents, u32)>,
    /// The first thing that is wrong.
    error: Option<String>,
}

impl KindBuilder {
    fn check(&mut self, result: Result<(), String>) {
        self.error = self.error.take().or(result.err());
    }

    fn build(self) -> Result<Kind, String> {
        if let Some(error) = self.error {
            return Err(error);
        }
        let mut kind = Kind::new(self.name, self.title, self.screen, self.slots)?;
        for recipe in self.recipes {
            kind.add_recipe(recipe)?;
        }
        kind.fuels = self.fuels;
        Ok(kind)
    }
}

#[derive(Clone)]
pub struct Placed {
    container: Arc<CustomContainer>,
    place: ContainerPlace,
}

const EVENTS: [(ContainerEvents, Events); 7] = [
    (ContainerEvents::CHECK, Events::CHECK),
    (ContainerEvents::START, Events::START),
    (ContainerEvents::DONE, Events::DONE),
    (ContainerEvents::CHANGED, Events::CHANGED),
    (ContainerEvents::OPENED, Events::OPENED),
    (ContainerEvents::CLOSED, Events::CLOSED),
    (ContainerEvents::TICK, Events::TICK),
];

const fn to_role(role: SlotRole) -> Role {
    match role {
        SlotRole::Storage => Role::Storage,
        SlotRole::Input => Role::Input,
        SlotRole::Fuel => Role::Fuel,
        SlotRole::Output => Role::Output,
    }
}

impl Host for PluginHostState {
    fn register_kind(
        &mut self,
        kind: Resource<ContainerKind>,
    ) -> wasmtime::Result<Result<(), String>> {
        let mut builder = self.take(kind)?;
        let Some(context) = self.active_context() else {
            return Ok(Ok(()));
        };
        let listener = match builder.listener.take() {
            Some((handler_id, events, tick_interval)) => {
                let name = Event::get_name_static();
                let priority = EventPriority::Normal;
                Some(ContainerListener {
                    handler: Arc::new(
                        self.event_handler(&context, handler_id, name, priority, true)?,
                    ),
                    wanted: EVENTS
                        .into_iter()
                        .filter(|(event, _)| events.contains(*event))
                        .map(|(_, event)| event)
                        .collect(),
                    tick_interval,
                })
            }
            None => None,
        };
        Ok(builder.build().and_then(|mut kind| {
            kind.listener = listener;
            context.register_container_kind(kind)
        }))
    }

    fn unregister_kind(&mut self, name: String) -> wasmtime::Result<bool> {
        let context = self.active_context();
        Ok(context.is_some_and(|context| context.unregister_container_kind(&name)))
    }

    fn place_container(
        &mut self,
        world: Resource<WitWorld>,
        position: WitBlockPos,
        kind: String,
    ) -> wasmtime::Result<Result<Resource<PlacedContainer>, String>> {
        let world = self.get(&world)?.clone();
        let position = to_block_pos(position);
        match world.place_container(position, &kind) {
            Ok(container) => Ok(Ok(self.add(Placed {
                container,
                place: ContainerPlace {
                    world,
                    holder: ContainerHolder::Block(position),
                },
            })?)),
            Err(error) => Ok(Err(error)),
        }
    }

    fn get_container(
        &mut self,
        world: Resource<WitWorld>,
        position: WitBlockPos,
    ) -> wasmtime::Result<Option<Resource<PlacedContainer>>> {
        let world = self.get(&world)?.clone();
        let position = to_block_pos(position);
        let Some(container) = world.get_custom_container(&position) else {
            return Ok(None);
        };
        let place = ContainerPlace {
            world,
            holder: ContainerHolder::Block(position),
        };
        self.add(Placed { container, place }).map(Some)
    }

    fn place_container_on_entity(
        &mut self,
        entity: Resource<WitEntity>,
        kind: String,
    ) -> wasmtime::Result<Result<Resource<PlacedContainer>, String>> {
        let entity = self.get(&entity)?;
        let place = ContainerPlace::on_entity(entity);
        match place.world.place_container_on(entity.as_ref(), &kind) {
            Ok(container) => Ok(Ok(self.add(Placed { container, place })?)),
            Err(error) => Ok(Err(error)),
        }
    }

    fn get_entity_container(
        &mut self,
        entity: Resource<WitEntity>,
    ) -> wasmtime::Result<Option<Resource<PlacedContainer>>> {
        let entity = self.get(&entity)?;
        let Some(container) = entity.get_entity().get_custom_container() else {
            return Ok(None);
        };
        let place = ContainerPlace::on_entity(entity);
        self.add(Placed { container, place }).map(Some)
    }
}

impl HostContainerKind for PluginHostState {
    fn new(
        &mut self,
        name: String,
        title: Resource<WitTextComponent>,
        screen: Screen,
    ) -> wasmtime::Result<Resource<ContainerKind>> {
        let title = self.take(title)?;
        self.add(KindBuilder {
            name,
            title,
            screen: from_wit_screen(screen),
            slots: Vec::new(),
            recipes: Vec::new(),
            fuels: Vec::new(),
            listener: None,
            error: None,
        })
    }

    fn add_slot(
        &mut self,
        kind: Resource<ContainerKind>,
        slot: u32,
        options: ContainerSlot,
    ) -> wasmtime::Result<()> {
        let kind = self.get_mut(&kind)?;
        kind.check(check_items(options.items.iter().flatten()));
        let options = SlotKind {
            role: to_role(options.role),
            accepts: options.items.map(Into::into),
            max_count: options.max_count,
            insert: to_faces(options.insert),
            extract: to_faces(options.extract),
        };
        kind.slots.push((slot as usize, options));
        Ok(())
    }

    fn add_fuel(
        &mut self,
        kind: Resource<ContainerKind>,
        items: Ingredient,
        ticks: u32,
    ) -> wasmtime::Result<()> {
        let kind = self.get_mut(&kind)?;
        match ingredient_items(items) {
            Ok(_) if ticks == 0 => kind.check(Err("fuel has to burn at least a tick".to_owned())),
            Ok(items) => kind.fuels.push((items, ticks)),
            Err(error) => kind.check(Err(error)),
        }
        Ok(())
    }

    fn set_handler(
        &mut self,
        kind: Resource<ContainerKind>,
        handler_id: u32,
        events: ContainerEvents,
        ticks: u32,
    ) -> wasmtime::Result<()> {
        self.get_mut(&kind)?.listener = Some((handler_id, events, ticks));
        Ok(())
    }

    fn drop(&mut self, kind: Resource<ContainerKind>) -> wasmtime::Result<()> {
        self.drop(kind)
    }
}

impl HostContainerKindWithStore<PluginHostState> for HasSelf<PluginHostState> {
    async fn add_recipe(
        accessor: &Accessor<PluginHostState, Self>,
        kind: Resource<ContainerKind>,
        recipe: ContainerRecipe,
    ) -> wasmtime::Result<Result<(), String>> {
        // All stacks are read, also after a mistake, because they have to leave the table.
        let mut error = None;
        let mut inputs = Vec::with_capacity(recipe.inputs.len());
        for input in recipe.inputs {
            match read_input(accessor, input.input).await? {
                Ok(item) => inputs.push(part(item, input.slot)),
                Err(reason) => error = error.or(Some(reason)),
            }
        }
        let mut outputs = Vec::with_capacity(recipe.outputs.len());
        for output in recipe.outputs {
            let stack = accessor.take_res(output.item)?.lock().await.clone();
            outputs.push(part(stack, output.slot));
        }
        if let Some(error) = error.or_else(|| check_outputs(&outputs).err()) {
            return Ok(Err(format!("recipe \"{}\": {error}", recipe.id)));
        }
        accessor.with(|mut host| {
            host.get().get_mut(&kind)?.recipes.push(Recipe {
                id: recipe.id,
                inputs,
                outputs,
                time: recipe.time,
            });
            Ok(Ok(()))
        })
    }
}

fn part<T>(item: T, slot: Option<u32>) -> RecipePart<T> {
    RecipePart {
        item,
        slot: slot.map(|slot| slot as usize),
    }
}

fn check_outputs(outputs: &[RecipePart<ItemStack>]) -> Result<(), String> {
    for RecipePart { item, .. } in outputs {
        if item.is_empty() {
            return Err("an output is empty".to_owned());
        }
        let max_count = item.get_max_stack_size();
        if item.item_count > max_count {
            let name = item.item.full_name();
            return Err(format!("a stack of {name} holds {max_count} at most"));
        }
    }
    Ok(())
}

impl HostPlacedContainer for PluginHostState {
    fn kind(&mut self, placed: Resource<PlacedContainer>) -> wasmtime::Result<String> {
        Ok(self.get(&placed)?.container.kind_name().to_owned())
    }

    fn position(
        &mut self,
        placed: Resource<PlacedContainer>,
    ) -> wasmtime::Result<Option<(Resource<WitWorld>, WitBlockPos)>> {
        let place = &self.get(&placed)?.place;
        let ContainerHolder::Block(position) = place.holder else {
            return Ok(None);
        };
        let world = place.world.clone();
        Ok(Some((self.add(world)?, to_wit_block_pos(position))))
    }

    fn get_entity(
        &mut self,
        placed: Resource<PlacedContainer>,
    ) -> wasmtime::Result<Option<Resource<WitEntity>>> {
        let ContainerHolder::Entity(entity) = &self.get(&placed)?.place.holder else {
            return Ok(None);
        };
        let entity = entity.clone();
        self.add(entity).map(Some)
    }

    fn get_inventory(
        &mut self,
        placed: Resource<PlacedContainer>,
    ) -> wasmtime::Result<Resource<WitInventory>> {
        let container = self.get(&placed)?.container.clone();
        self.add(InventoryProvider::Generic(container))
    }

    fn get_work(&mut self, placed: Resource<PlacedContainer>) -> wasmtime::Result<ContainerWork> {
        let work = self.get(&placed)?.container.work();
        Ok(ContainerWork {
            recipe: work.recipe,
            spent: work.spent,
            total: work.total,
            burn_left: work.burn_left,
            burn_total: work.burn_total,
        })
    }

    fn set_work(
        &mut self,
        placed: Resource<PlacedContainer>,
        work: ContainerWork,
    ) -> wasmtime::Result<()> {
        self.get(&placed)?.container.update_work(|now| {
            *now = Work {
                recipe: work.recipe,
                spent: work.spent,
                total: work.total,
                burn_left: work.burn_left,
                burn_total: work.burn_total,
            };
        });
        Ok(())
    }

    fn get_viewers(
        &mut self,
        placed: Resource<PlacedContainer>,
    ) -> wasmtime::Result<Vec<Resource<WitPlayer>>> {
        let viewers = self.get(&placed)?.container.viewers();
        viewers.into_iter().map(|player| self.add(player)).collect()
    }

    fn is_removed(&mut self, placed: Resource<PlacedContainer>) -> wasmtime::Result<bool> {
        Ok(self.get(&placed)?.container.is_removed())
    }

    fn set_custom_data(
        &mut self,
        placed: Resource<PlacedContainer>,
        namespace: String,
        key: String,
        value: WitNbtTree,
    ) -> wasmtime::Result<()> {
        let value = from_wit_nbt_tree(&value).map_err(wasmtime::Error::msg)?;
        let container = &self.get(&placed)?.container;
        container.set_data(&namespace, &key, Some(value));
        Ok(())
    }

    fn get_custom_data(
        &mut self,
        placed: Resource<PlacedContainer>,
        namespace: String,
        key: String,
    ) -> wasmtime::Result<Option<WitNbtTree>> {
        let value = self.get(&placed)?.container.data(&namespace, &key);
        Ok(value.map(to_wit_nbt_tree))
    }

    fn remove_custom_data(
        &mut self,
        placed: Resource<PlacedContainer>,
        namespace: String,
        key: String,
    ) -> wasmtime::Result<()> {
        self.get(&placed)?
            .container
            .set_data(&namespace, &key, None);
        Ok(())
    }

    fn has_custom_data(
        &mut self,
        placed: Resource<PlacedContainer>,
        namespace: String,
        key: String,
    ) -> wasmtime::Result<bool> {
        let container = &self.get(&placed)?.container;
        Ok(container.data(&namespace, &key).is_some())
    }

    fn drop(&mut self, placed: Resource<PlacedContainer>) -> wasmtime::Result<()> {
        self.drop(placed)
    }
}

impl HostPlacedContainerWithStore<PluginHostState> for HasSelf<PluginHostState> {
    async fn open(
        accessor: &Accessor<PluginHostState, Self>,
        placed: Resource<PlacedContainer>,
        player: Resource<WitPlayer>,
    ) -> wasmtime::Result<bool> {
        let Placed { container, place } = accessor.get_res(&placed)?;
        let player = accessor.get_res(&player)?;
        run_blocking(accessor, move || container.open(&place, &player)).await
    }

    async fn remove(
        accessor: &Accessor<PluginHostState, Self>,
        placed: Resource<PlacedContainer>,
        drop_items: bool,
    ) -> wasmtime::Result<bool> {
        let Placed { container, place } = accessor.get_res(&placed)?;
        run_blocking(accessor, move || {
            // Another one can be there by now.
            let is_there = |there| Arc::ptr_eq(&there, &container);
            match &place.holder {
                ContainerHolder::Block(position) => {
                    let there = place.world.get_custom_container(position);
                    there.is_some_and(is_there)
                        && place.world.remove_custom_container(position, drop_items)
                }
                ContainerHolder::Entity(entity) => {
                    let entity = entity.get_entity();
                    entity.get_custom_container().is_some_and(is_there)
                        && place.world.remove_container_from(entity, drop_items)
                }
            }
        })
        .await
    }
}

/// The event as its handler can change it.
fn change_event<T>(
    event: &SharedEvent,
    change: impl FnOnce(&mut Action) -> Option<T>,
) -> Option<T> {
    let mut event = lock_event(event);
    let event = event.as_mut().and_then(QueuedEvent::write::<Event>)?;
    change(&mut event.action)
}

impl PluginHostState {
    pub(crate) fn container_event(
        &mut self,
        event: &SharedEvent,
    ) -> wasmtime::Result<Option<ContainerEvent>> {
        let event = {
            let event = lock_event(event);
            event.as_ref().and_then(QueuedEvent::read::<Event>).cloned()
        };
        let Some(event) = event else {
            return Ok(None);
        };
        let action = match event.action {
            Action::Check { .. } => ContainerAction::Check,
            Action::Start { recipe, time, .. } => {
                ContainerAction::Start(ContainerStart { recipe, time })
            }
            Action::Done {
                recipe, results, ..
            } => {
                let outputs = results.into_iter().map(|output| {
                    Ok::<_, wasmtime::Error>(ContainerOutput {
                        item: self.add(Arc::new(Mutex::new(output.item)))?,
                        slot: output.slot.map(|slot| slot as u32),
                    })
                });
                let outputs = outputs.collect::<Result<_, _>>()?;
                ContainerAction::Done(ContainerResult { recipe, outputs })
            }
            Action::Changed { changes, player } => {
                let changes = changes.into_iter().map(|change| {
                    Ok::<_, wasmtime::Error>(ContainerChange {
                        slot: change.slot as u32,
                        before: self.content(change.before)?,
                        after: self.content(change.after)?,
                    })
                });
                let changes = changes.collect::<Result<_, _>>()?;
                let player = player.map(|player| self.add(player)).transpose()?;
                ContainerAction::Changed(ContainerChanges { player, changes })
            }
            Action::Opened(player) => ContainerAction::Opened(self.add(player)?),
            Action::Closed(player) => ContainerAction::Closed(self.add(player)?),
            Action::Tick => ContainerAction::Tick,
        };
        let container = self.add(Placed {
            container: event.container,
            place: event.place,
        })?;
        Ok(Some(ContainerEvent { container, action }))
    }

    fn content(&mut self, stack: ItemStack) -> wasmtime::Result<Option<Resource<WitItemStack>>> {
        let stack = (!stack.is_empty()).then(|| Arc::new(Mutex::new(stack)));
        stack.map(|stack| self.add(stack)).transpose()
    }

    pub(crate) fn set_recipe_outputs(
        &mut self,
        event: &SharedEvent,
        outputs: Vec<ContainerOutput>,
    ) -> wasmtime::Result<Result<(), String>> {
        let mut changed = Vec::with_capacity(outputs.len());
        let mut is_in_use = false;
        for output in outputs {
            match self.take(output.item)?.try_lock() {
                Ok(stack) => changed.push(part(stack.clone(), output.slot)),
                Err(_) => is_in_use = true,
            }
        }
        if is_in_use {
            return Ok(Err("an item stack is in use".to_owned()));
        }
        if let Err(error) = check_outputs(&changed) {
            return Ok(Err(error));
        }
        let kind = {
            let event = lock_event(event);
            let event = event.as_ref().and_then(QueuedEvent::read::<Event>);
            event.and_then(|event| event.container.kind())
        };
        let Some(kind) = kind else {
            return Ok(Err(NO_RECIPE.to_owned()));
        };
        if let Err(error) = kind.check_outputs(&changed) {
            return Ok(Err(error));
        }
        let is_set = change_event(event, |action| match action {
            Action::Done { results, .. } => {
                *results = changed;
                Some(())
            }
            _ => None,
        });
        Ok(is_set.ok_or_else(|| NO_RECIPE.to_owned()))
    }
}

pub fn stop_recipe(event: &SharedEvent) -> Result<(), ()> {
    let is_stopped = change_event(event, |action| match action {
        Action::Check { is_allowed } => {
            *is_allowed = false;
            Some(())
        }
        Action::Start { is_cancelled, .. } | Action::Done { is_cancelled, .. } => {
            *is_cancelled = true;
            Some(())
        }
        _ => None,
    });
    is_stopped.ok_or(())
}

pub fn set_recipe_time(event: &SharedEvent, ticks: u32) -> Result<(), ()> {
    let is_set = change_event(event, |action| match action {
        Action::Start { time, .. } => {
            *time = ticks;
            Some(())
        }
        _ => None,
    });
    is_set.ok_or(())
}
