use puffkin_data::item_stack::ItemStack;
use puffkin_data::recipes::RecipeIngredientTypes;
use puffkin_inventory::player::player_inventory::PlayerInventory;
use puffkin_protocol::codec::recipe::OwnedRecipeIngredient;

#[derive(Clone, Copy)]
pub enum GenericIngredient<'a> {
    Vanilla(&'a RecipeIngredientTypes),
    Dynamic(&'a OwnedRecipeIngredient),
}

impl GenericIngredient<'_> {
    /// Whether the recipe takes such items. It can need more of them.
    #[must_use]
    pub fn matches(&self, stack: &ItemStack) -> bool {
        match self {
            Self::Vanilla(v) => v.match_item(stack.item),
            Self::Dynamic(d) => d.matches_except_count(stack),
        }
    }

    /// How many items the recipe takes.
    #[must_use]
    pub const fn count(&self) -> u8 {
        match self {
            Self::Vanilla(_) => 1,
            Self::Dynamic(d) => d.count(),
        }
    }

    const fn needs_components(&self) -> bool {
        matches!(self, Self::Dynamic(OwnedRecipeIngredient::Stack(_)))
    }

    /// Whether the recipe book puts such items into the grid.
    fn takes(&self, stack: &ItemStack) -> bool {
        self.matches(stack) && (self.needs_components() || is_usable_for_crafting(stack))
    }
}

/// Vanilla `Inventory.isUsableForCrafting`.
fn is_usable_for_crafting(stack: &ItemStack) -> bool {
    let is_damaged = stack.is_damageable() && !stack.is_unbreakable() && stack.get_damage() > 0;
    !is_damaged && !stack.has_enchantments() && !stack.has_custom_name()
}

/// Vanilla `ServerPlaceRecipe.testClearGrid`: whether the inventory has room for what is in the
/// grid.
pub fn test_clear_grid(inventory: &PlayerInventory, grid: &[ItemStack]) -> bool {
    let free_slots = inventory
        .main_inventory
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .filter(|stack| stack.is_empty())
        .count();
    let mut in_free_slots: Vec<ItemStack> = Vec::new();
    for stack in grid {
        if stack.is_empty() || inventory.get_occupied_slot_with_room_for_stack(stack) != -1 {
            continue;
        }
        if let Some(other) = in_free_slots.iter_mut().find(|other| {
            other.item == stack.item
                && other.item_count + stack.item_count <= other.get_max_stack_size()
        }) {
            other.increment(stack.item_count);
        } else if in_free_slots.len() < free_slots {
            in_free_slots.push(stack.clone());
        } else {
            return false;
        }
    }
    true
}

/// Finds items for the ingredients of a recipe, like vanilla's `StackedItemContents`.
pub struct StackedItemContents<'a> {
    ingredients: &'a [GenericIngredient<'a>],
    by_components: bool,
    /// Each kind of item that an ingredient takes, and how many there are.
    items: Vec<(ItemStack, u32)>,
    /// The `items` that each ingredient takes.
    candidates: Vec<Vec<usize>>,
}

impl<'a> StackedItemContents<'a> {
    #[must_use]
    pub fn new(ingredients: &'a [GenericIngredient<'a>], stacks: &[ItemStack]) -> Self {
        let mut contents = Self {
            ingredients,
            by_components: ingredients.iter().any(GenericIngredient::needs_components),
            items: Vec::new(),
            candidates: Vec::new(),
        };
        for stack in stacks {
            if stack.is_empty() || !ingredients.iter().any(|one| one.takes(stack)) {
                continue;
            }
            let known = (contents.items.iter()).position(|(item, _)| contents.is_same(item, stack));
            if let Some(known) = known {
                contents.items[known].1 += u32::from(stack.item_count);
            } else {
                let count = u32::from(stack.item_count);
                contents.items.push((stack.clone(), count));
            }
        }
        contents.candidates = ingredients
            .iter()
            .map(|ingredient| {
                (0..contents.items.len())
                    .filter(|item| ingredient.takes(&contents.items[*item].0))
                    .collect()
            })
            .collect();
        contents
    }

    fn is_same(&self, item: &ItemStack, stack: &ItemStack) -> bool {
        if self.by_components {
            item.are_items_and_components_equal(stack)
        } else {
            item.item.id == stack.item.id && item.get_max_stack_size() == stack.get_max_stack_size()
        }
    }

    /// How many results there are enough items for.
    #[must_use]
    pub fn biggest_craftable(&self) -> u8 {
        (1..=64)
            .rev()
            .find(|amount| self.pick(*amount).is_some())
            .unwrap_or(0)
    }

    /// The item for each ingredient, if there are enough for this many results.
    #[must_use]
    pub fn pick(&self, amount: u8) -> Option<Vec<&ItemStack>> {
        let mut left: Vec<u32> = self.items.iter().map(|(_, count)| *count).collect();
        let mut picked = vec![None; self.ingredients.len()];
        for ingredient in 0..self.ingredients.len() {
            let mut visited = vec![false; self.items.len()];
            if !self.assign(ingredient, amount, &mut left, &mut picked, &mut visited) {
                return None;
            }
        }
        picked
            .into_iter()
            .map(|item| item.map(|item: usize| &self.items[item].0))
            .collect()
    }

    fn needed(&self, ingredient: usize, amount: u8) -> u32 {
        u32::from(amount) * u32::from(self.ingredients[ingredient].count())
    }

    /// Gives the ingredient an item. If too few are left, another ingredient that has the item
    /// switches to one that it takes as well.
    fn assign(
        &self,
        ingredient: usize,
        amount: u8,
        left: &mut [u32],
        picked: &mut [Option<usize>],
        visited: &mut [bool],
    ) -> bool {
        let needed = self.needed(ingredient, amount);
        let candidates = self.candidates[ingredient]
            .iter()
            .copied()
            .filter(|item| u32::from(self.items[*item].0.get_max_stack_size()) >= needed);
        let mut free = candidates
            .clone()
            .find(|item| !visited[*item] && left[*item] >= needed);
        for item in candidates {
            if free.is_some() {
                break;
            }
            if visited[item] {
                continue;
            }
            visited[item] = true;
            for other in 0..picked.len() {
                let freed = self.needed(other, amount);
                if picked[other] == Some(item)
                    && left[item] + freed >= needed
                    && self.assign(other, amount, left, picked, visited)
                {
                    left[item] += freed;
                    free = Some(item);
                    break;
                }
            }
        }
        let Some(item) = free else {
            return false;
        };
        left[item] -= needed;
        picked[ingredient] = Some(item);
        true
    }

    /// Takes up to `count` of a picked item out of the inventory, all with the same components.
    pub fn take(&self, inventory: &PlayerInventory, picked: &ItemStack, count: u8) -> ItemStack {
        let mut taken = ItemStack::EMPTY.clone();
        let mut main_inventory = inventory
            .main_inventory
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for stack in main_inventory.iter_mut() {
            if taken.item_count >= count {
                break;
            }
            if stack.is_empty()
                || !self.is_same(picked, stack)
                || !(self.by_components || is_usable_for_crafting(stack))
                || !(taken.is_empty() || taken.are_items_and_components_equal(stack))
            {
                continue;
            }
            let part = stack.split(stack.item_count.min(count - taken.item_count));
            if taken.is_empty() {
                taken = part;
            } else {
                taken.increment(part.item_count);
            }
        }
        taken
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use puffkin_data::item::Item;

    /// The planks that only the second ingredient takes must not go to the first one.
    #[test]
    fn picks_leave_items_for_the_ingredients_that_need_them() {
        let any = RecipeIngredientTypes::Tagged("#minecraft:planks");
        let oak = RecipeIngredientTypes::Simple("minecraft:oak_planks");
        let ingredients = [
            GenericIngredient::Vanilla(&any),
            GenericIngredient::Vanilla(&oak),
        ];
        let stacks = [
            ItemStack::new(3, &Item::OAK_PLANKS),
            ItemStack::new(2, &Item::BIRCH_PLANKS),
        ];
        let contents = StackedItemContents::new(&ingredients, &stacks);
        assert_eq!(contents.biggest_craftable(), 2);
        let picked = contents.pick(2).unwrap();
        assert_eq!(picked[0].item, &Item::BIRCH_PLANKS);
        assert_eq!(picked[1].item, &Item::OAK_PLANKS);
        assert!(contents.pick(3).is_none());
    }
}
