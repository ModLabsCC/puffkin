//! What a container makes of what is in it.

use puffkin_data::item_stack::ItemStack;
use puffkin_protocol::codec::recipe::OwnedRecipeIngredient;

use super::kind::{ContainerKind, SlotRole};

/// Something that goes into a slot or comes out of one.
#[derive(Clone)]
pub struct RecipePart<T> {
    pub item: T,
    /// Any slot with the right role if there is none.
    pub slot: Option<usize>,
}

impl<T> RecipePart<T> {
    fn slots(&self, kind: &ContainerKind, role: SlotRole) -> impl Iterator<Item = usize> {
        kind.slots_with(role)
            .filter(|slot| self.slot.is_none_or(|wanted| wanted == *slot))
    }

    fn check_slot(&self, kind: &ContainerKind, role: SlotRole) -> Result<(), String> {
        if self.slots(kind, role).next().is_some() {
            return Ok(());
        }
        let role = if role == SlotRole::Input {
            "inputs"
        } else {
            "outputs"
        };
        Err(self.slot.map_or_else(
            || format!("the container has no slot for {role}"),
            |slot| format!("slot {slot} is not for {role}"),
        ))
    }
}

pub struct ContainerRecipe {
    /// Unique among the recipes of the container. The progress is saved with it.
    pub id: String,
    /// They can be spread over several slots.
    pub inputs: Vec<RecipePart<OwnedRecipeIngredient>>,
    pub outputs: Vec<RecipePart<ItemStack>>,
    /// In ticks.
    pub time: u32,
}

impl ContainerRecipe {
    pub(super) fn check(&self, kind: &ContainerKind) -> Result<(), String> {
        if self.inputs.is_empty() {
            return Err("it needs an input".to_owned());
        }
        if self.time == 0 {
            return Err("it has to take at least one tick".to_owned());
        }
        for input in &self.inputs {
            if input.item.count() == 0 {
                return Err("an input needs at least one item".to_owned());
            }
            input.check_slot(kind, SlotRole::Input)?;
        }
        kind.check_outputs(&self.outputs)
    }

    /// How many items the recipe takes from which slots. `None` if something is missing.
    ///
    /// Each input takes what it finds first, so an input for a single item belongs before one that
    /// also takes that item.
    pub(super) fn find_inputs(
        &self,
        kind: &ContainerKind,
        items: &[ItemStack],
    ) -> Option<Vec<(usize, u8)>> {
        let mut taken: Vec<(usize, u8)> = Vec::new();
        for input in &self.inputs {
            let mut missing = input.item.count();
            for slot in input.slots(kind, SlotRole::Input) {
                let Some(stack) = items.get(slot) else {
                    continue;
                };
                if !input.item.matches_except_count(stack) {
                    continue;
                }
                let used: u8 = taken
                    .iter()
                    .filter(|(other, _)| *other == slot)
                    .map(|(_, count)| count)
                    .sum();
                let count = missing.min(stack.item_count.saturating_sub(used));
                if count > 0 {
                    taken.push((slot, count));
                    missing -= count;
                }
            }
            if missing > 0 {
                return None;
            }
        }
        Some(taken)
    }
}

impl ContainerKind {
    /// # Errors
    /// The outputs would never fit into a container of this kind.
    pub fn check_outputs(&self, outputs: &[RecipePart<ItemStack>]) -> Result<(), String> {
        for output in outputs {
            output.check_slot(self, SlotRole::Output)?;
        }
        let mut empty = vec![ItemStack::EMPTY.clone(); self.slot_count()];
        if !put_results(self, &mut empty, outputs) {
            return Err("the outputs don't fit into the container".to_owned());
        }
        Ok(())
    }
}

/// Puts `results` into the output slots. If it returns `false`, some of them had no room.
pub(super) fn put_results(
    kind: &ContainerKind,
    items: &mut [ItemStack],
    results: &[RecipePart<ItemStack>],
) -> bool {
    results.iter().all(|result| {
        // Copied for a fresh uid, a plain clone would share the one of the recipe.
        let mut left = result.item.copy_with_count(result.item.item_count);
        for into_empty in [false, true] {
            for slot in result.slots(kind, SlotRole::Output) {
                let max_count = kind.slot(slot).map_or(0, |slot| slot.max_count);
                let Some(stack) = items.get_mut(slot) else {
                    continue;
                };
                if left.is_empty() || stack.is_empty() != into_empty {
                    continue;
                }
                let room = max_count.min(left.get_max_stack_size());
                if into_empty {
                    *stack = left.split(room.min(left.item_count));
                } else if stack.are_items_and_components_equal(&left) {
                    let moved = left.item_count.min(room.saturating_sub(stack.item_count));
                    left.decrement(moved);
                    stack.increment(moved);
                }
            }
        }
        left.is_empty()
    })
}
