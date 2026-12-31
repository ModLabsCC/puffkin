//! Works off the recipes, in the way a furnace does.

use std::sync::Arc;

use puffkin_data::entity::EntityType;
use puffkin_data::item_stack::ItemStack;
use puffkin_nbt::compound::NbtCompound;

use super::event::{ContainerAction, ContainerEvents, ContainerHolder, ContainerPlace};
use super::kind::{ContainerKind, SlotRole};
use super::recipe::{ContainerRecipe, RecipePart, put_results};
use super::{ContainerListener, CustomContainer};
use crate::entity::{Entity, item::ItemEntity};

/// Ticks until the plugin is asked again whether a recipe may go on.
const CHECK_INTERVAL: u32 = 20;
/// Vanilla `AbstractFurnaceBlockEntity.BURN_COOL_SPEED`.
const BURN_COOL_SPEED: u32 = 2;

const RECIPE: &str = "recipe";
const SPENT: &str = "spent";
const TOTAL: &str = "total";
const BURN_LEFT: &str = "burn_left";
const BURN_TOTAL: &str = "burn_total";

/// How far a container is, in ticks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Work {
    pub recipe: Option<String>,
    pub spent: u32,
    pub total: u32,
    /// How long the fuel still burns.
    pub burn_left: u32,
    pub burn_total: u32,
}

#[derive(Default)]
pub(super) struct WorkState {
    work: Work,
    /// The recipe that the items are right for, and [`CustomContainer::count`] at that time.
    found: Option<(u32, Option<usize>)>,
    /// What the plugin made of the results. They wait for room.
    results: Option<Vec<RecipePart<ItemStack>>>,
    /// Ticks for which the last answer of the plugin counts.
    answer: Option<(bool, u32)>,
    /// Nothing happens until [`CustomContainer::count`] is another one.
    idle_at: Option<u32>,
    ticks: u32,
}

enum Crafted {
    Done,
    NoRoom,
    /// Somebody took an input away.
    Missing,
}

impl WorkState {
    pub(super) fn from_nbt(nbt: &NbtCompound) -> Self {
        let ticks = |name| nbt.get_int(name).unwrap_or(0).max(0) as u32;
        let work = Work {
            recipe: nbt.get_string(RECIPE).map(ToOwned::to_owned),
            spent: ticks(SPENT),
            total: ticks(TOTAL),
            burn_left: ticks(BURN_LEFT),
            burn_total: ticks(BURN_TOTAL),
        };
        Self {
            work,
            ..Self::default()
        }
    }

    pub(super) fn to_nbt(&self) -> Option<NbtCompound> {
        if self.work == Work::default() {
            return None;
        }
        let work = &self.work;
        let mut nbt = NbtCompound::new();
        if let Some(recipe) = &work.recipe {
            nbt.put_string(RECIPE, recipe.clone());
        }
        for (name, ticks) in [
            (SPENT, work.spent),
            (TOTAL, work.total),
            (BURN_LEFT, work.burn_left),
            (BURN_TOTAL, work.burn_total),
        ] {
            nbt.put_int(name, i32::try_from(ticks).unwrap_or(i32::MAX));
        }
        Some(nbt)
    }

    /// Starts from the beginning, or not at all without a recipe.
    fn start_over(&mut self, recipe: Option<&ContainerRecipe>) {
        self.work.recipe = recipe.map(|recipe| recipe.id.clone());
        self.work.spent = 0;
        self.work.total = recipe.map_or(0, |recipe| recipe.time);
        self.results = None;
    }

    /// The progress goes back while it can't go on, like in a furnace without fuel.
    const fn cool_down(&mut self) {
        self.work.spent = self.work.spent.saturating_sub(BURN_COOL_SPEED);
    }

    /// Whether the plugin still has to be asked. Counts down until then.
    const fn needs_answer(&mut self) -> bool {
        match &mut self.answer {
            Some((_, ticks)) if *ticks > 0 => {
                *ticks -= 1;
                false
            }
            _ => true,
        }
    }
}

impl CustomContainer {
    #[must_use]
    pub fn work(&self) -> Work {
        self.lock_work().work.clone()
    }

    /// Changes how far the container is. Without recipes it only counts down the fuel, so a plugin
    /// can show a progress of its own.
    pub fn update_work(&self, update: impl FnOnce(&mut Work)) {
        let mut state = self.lock_work();
        update(&mut state.work);
        state.idle_at = None;
        drop(state);
        self.changes.mark_unsaved();
    }

    /// Whether [`Self::tick`] would do anything now.
    pub(super) fn has_work(&self) -> bool {
        let Some(kind) = self.kind() else {
            return false;
        };
        let is_idle = {
            let state = self.lock_work();
            state.work.burn_left == 0
                && (kind.recipes.is_empty() || state.idle_at == Some(self.count()))
        };
        !is_idle
            || kind.listener_for(ContainerEvents::TICK).is_some()
            || self.has_unknown_changes(&kind)
    }

    pub fn tick(self: &Arc<Self>, place: &ContainerPlace) {
        // Before the kind and the items: what changes in between is another count afterwards.
        let count = self.count();
        let Some(kind) = self.kind() else {
            return;
        };
        self.report_changes(place, None);
        self.tick_plugin(&kind, place);
        let mut state = self.lock_work();
        state.work.burn_left = state.work.burn_left.saturating_sub(1);
        if kind.recipes.is_empty() {
            return;
        }
        let Some(recipe) = self.find_recipe(&kind, count, &mut state) else {
            state.start_over(None);
            state.idle_at = Some(count);
            return;
        };
        if state.work.recipe.as_ref() != Some(&recipe.id) {
            state.start_over(Some(recipe));
        }
        if let Some(results) = &state.results
            && !put_results(&kind, &mut self.read_items().clone(), results)
        {
            state.idle_at = Some(count);
            return;
        }
        drop(state);

        let can_burn = self.can_burn(&kind);
        if !can_burn || !self.is_allowed(&kind, place) {
            let mut state = self.lock_work();
            state.cool_down();
            if !can_burn && state.work.spent == 0 {
                state.idle_at = Some(count);
            }
            return;
        }
        if !self.start(&kind, recipe, place) || !self.keep_burning(&kind, place) {
            return;
        }
        let mut state = self.lock_work();
        state.work.spent += 1;
        if state.work.spent < state.work.total {
            return;
        }
        let results = state.results.take();
        drop(state);
        let Some(results) = results.or_else(|| self.results_of(&kind, recipe, place)) else {
            self.lock_work().work.spent = 0;
            return;
        };
        let mut state = self.lock_work();
        match self.craft(&kind, recipe, &results) {
            Crafted::Done | Crafted::Missing => state.work.spent = 0,
            Crafted::NoRoom => state.results = Some(results),
        }
    }

    fn tick_plugin(self: &Arc<Self>, kind: &ContainerKind, place: &ContainerPlace) {
        let Some(listener) = kind.listener_for(ContainerEvents::TICK) else {
            return;
        };
        let ticks = {
            let mut state = self.lock_work();
            state.ticks = state.ticks.wrapping_add(1);
            state.ticks
        };
        if ticks.is_multiple_of(listener.tick_interval.max(1)) {
            listener.tell(self, place, ContainerAction::Tick);
        }
    }

    /// The recipe whose inputs are there and whose outputs have room.
    fn find_recipe<'a>(
        &self,
        kind: &'a ContainerKind,
        count: u32,
        state: &mut WorkState,
    ) -> Option<&'a ContainerRecipe> {
        let index = match state.found {
            Some((found_at, index)) if found_at == count => index,
            _ => {
                let items = self.read_items();
                let index = kind
                    .recipes
                    .iter()
                    .position(|recipe| recipe.find_inputs(kind, &items).is_some())
                    .filter(|index| {
                        put_results(kind, &mut items.clone(), &kind.recipes[*index].outputs)
                    });
                state.found = Some((count, index));
                index
            }
        };
        kind.recipes.get(index?)
    }

    /// Whether the plugin lets the container work.
    fn is_allowed(self: &Arc<Self>, kind: &ContainerKind, place: &ContainerPlace) -> bool {
        let listener = kind.listener_for(ContainerEvents::CHECK);
        let mut state = self.lock_work();
        // A cancelled start waits as well.
        if !state.needs_answer() {
            return state.answer.is_none_or(|(is_allowed, _)| is_allowed);
        }
        state.answer = None;
        drop(state);
        let Some(listener) = listener else {
            return true;
        };
        let check = ContainerAction::Check { is_allowed: true };
        let answer = listener.tell(self, place, check);
        let is_allowed = !matches!(answer, ContainerAction::Check { is_allowed: false });
        self.lock_work().answer = Some((is_allowed, CHECK_INTERVAL - 1));
        is_allowed
    }

    /// Whether fuel burns or is there to be lit. Without a slot for it, none is needed.
    fn can_burn(&self, kind: &ContainerKind) -> bool {
        let mut slots = kind.slots_with(SlotRole::Fuel).peekable();
        if slots.peek().is_none() || self.lock_work().work.burn_left > 0 {
            return true;
        }
        let items = self.read_items();
        slots.any(|slot| {
            items
                .get(slot)
                .is_some_and(|stack| !stack.is_empty() && kind.burn_time(stack).is_some())
        })
    }

    /// Lights new fuel if the last one is burnt. `false` if somebody took it away.
    fn keep_burning(&self, kind: &ContainerKind, place: &ContainerPlace) -> bool {
        if kind.slots_with(SlotRole::Fuel).next().is_none() || self.lock_work().work.burn_left > 0 {
            return true;
        }
        let burnt = self.change_items(|items| {
            kind.slots_with(SlotRole::Fuel).find_map(|slot| {
                let stack = items.get_mut(slot).filter(|stack| !stack.is_empty())?;
                let ticks = kind.burn_time(stack)?;
                let remainder = stack.item.crafting_remainder;
                stack.decrement(1);
                let remainder = remainder.map(|item| ItemStack::new(1, item));
                if stack.is_empty() {
                    *stack = remainder.unwrap_or_else(|| ItemStack::EMPTY.clone());
                    return Some((ticks, None));
                }
                Some((ticks, remainder))
            })
        });
        let Some((ticks, remainder)) = burnt else {
            return false;
        };
        let mut state = self.lock_work();
        state.work.burn_left = ticks;
        state.work.burn_total = ticks;
        drop(state);
        if let Some(remainder) = remainder {
            place.drop_item(remainder);
        }
        true
    }

    /// Asks the plugin before the first tick of a recipe. `false` if it doesn't want it.
    fn start(
        self: &Arc<Self>,
        kind: &ContainerKind,
        recipe: &ContainerRecipe,
        place: &ContainerPlace,
    ) -> bool {
        let work = self.work();
        let Some(listener) = kind.listener_for(ContainerEvents::START) else {
            return true;
        };
        if work.spent > 0 {
            return true;
        }
        let start = ContainerAction::Start {
            recipe: recipe.id.clone(),
            time: recipe.time,
            is_cancelled: false,
        };
        let ContainerAction::Start {
            time, is_cancelled, ..
        } = listener.tell(self, place, start)
        else {
            return true;
        };
        let mut state = self.lock_work();
        if is_cancelled {
            state.answer = Some((false, CHECK_INTERVAL - 1));
        } else {
            state.work.total = time.max(1);
        }
        !is_cancelled
    }

    /// Takes the inputs and puts the results in, both or neither.
    fn craft(
        &self,
        kind: &ContainerKind,
        recipe: &ContainerRecipe,
        results: &[RecipePart<ItemStack>],
    ) -> Crafted {
        let mut crafted = Crafted::Missing;
        self.change_items(|items| {
            // Again, because a player, a hopper or the plugin can have changed the slots.
            let inputs = recipe.find_inputs(kind, items)?;
            let mut after = items.to_vec();
            if !put_results(kind, &mut after, results) {
                crafted = Crafted::NoRoom;
                return None;
            }
            for (slot, count) in inputs {
                after[slot].decrement(count);
            }
            for (stack, after) in items.iter_mut().zip(after) {
                *stack = after;
            }
            crafted = Crafted::Done;
            Some(())
        });
        crafted
    }

    /// Asks the plugin what comes out of a recipe. `None` if nothing should.
    fn results_of(
        self: &Arc<Self>,
        kind: &ContainerKind,
        recipe: &ContainerRecipe,
        place: &ContainerPlace,
    ) -> Option<Vec<RecipePart<ItemStack>>> {
        let results = recipe.outputs.clone();
        let Some(listener) = kind.listener_for(ContainerEvents::DONE) else {
            return Some(results);
        };
        let done = ContainerAction::Done {
            recipe: recipe.id.clone(),
            results,
            is_cancelled: false,
        };
        match listener.tell(self, place, done) {
            ContainerAction::Done {
                results,
                is_cancelled: false,
                ..
            } => Some(results),
            _ => None,
        }
    }
}

impl ContainerKind {
    /// The plugin, if it wants to hear of `event`.
    pub(super) fn listener_for(&self, event: ContainerEvents) -> Option<&ContainerListener> {
        self.listener
            .as_ref()
            .filter(|listener| listener.wanted.contains(event))
    }
}

impl ContainerPlace {
    fn drop_item(&self, stack: ItemStack) {
        let position = match &self.holder {
            ContainerHolder::Block(position) => position.to_centered_f64(),
            ContainerHolder::Entity(entity) => entity.get_entity().pos.load(),
        };
        let entity = Entity::new(self.world.clone(), position, &EntityType::ITEM);
        self.world
            .spawn_entity(Arc::new(ItemEntity::new(entity, stack)));
    }
}
