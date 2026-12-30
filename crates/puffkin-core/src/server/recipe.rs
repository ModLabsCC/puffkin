use std::collections::BTreeSet;
use std::sync::RwLock;

use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::recipes::{
    CookingRecipe, CookingRecipeKind, get_cooking_recipe_with_ingredient, get_recipe_experience,
};
use puffkin_inventory::crafting::crafting_screen_handler::RecipeResult;
use puffkin_inventory::crafting::recipe_property_set::RecipePropertySet;
use puffkin_inventory::crafting::recipe_provider::RecipeProvider;
pub use puffkin_protocol::codec::recipe::DynamicRecipe;
use puffkin_protocol::codec::recipe::{OwnedCookingRecipe, OwnedCookingRecipeType};
use puffkin_protocol::java::client::play::CUpdateRecipes;
use puffkin_protocol::ser::WritingError;

use crate::world::World;

/// What a furnace, smoker, blast furnace or campfire makes of an item.
pub enum Cooking {
    BuiltIn(&'static CookingRecipe),
    /// Of a data pack or plugin.
    Added(OwnedCookingRecipe),
}

impl Cooking {
    /// The recipe for `item` in `world`. Built-in ones come first, like in crafting.
    #[must_use]
    pub fn find(world: Option<&World>, item: &Item, kind: CookingRecipeKind) -> Option<Self> {
        if item == &Item::AIR {
            return None;
        }
        get_cooking_recipe_with_ingredient(item, kind)
            .map(Self::BuiltIn)
            .or_else(|| {
                let recipes = &world?.server.upgrade()?.recipe_manager;
                recipes.cooking(item, kind).map(Self::Added)
            })
    }

    /// The experience that the recipe `id` gives.
    #[must_use]
    pub fn experience(world: Option<&World>, id: &str) -> Option<f32> {
        get_recipe_experience(id).or_else(|| {
            let recipes = &world?.server.upgrade()?.recipe_manager;
            recipes.cooking_experience(id)
        })
    }

    #[must_use]
    pub fn id(&self) -> &str {
        match self {
            Self::BuiltIn(recipe) => recipe.recipe_id,
            Self::Added(recipe) => &recipe.recipe_id,
        }
    }

    /// The time it takes in ticks.
    #[must_use]
    pub const fn time(&self) -> i32 {
        match self {
            Self::BuiltIn(recipe) => recipe.cookingtime,
            Self::Added(recipe) => recipe.cooking_time,
        }
    }

    /// Empty if there is no such item.
    #[must_use]
    pub fn result(&self) -> ItemStack {
        match self {
            Self::BuiltIn(recipe) => ItemStack::from(&recipe.result),
            Self::Added(recipe) => RecipeResult::from_owned(&recipe.result).to_item_stack(),
        }
    }
}

pub struct RecipeManager {
    dynamic_recipes: RwLock<Vec<DynamicRecipe>>,
}

impl Default for RecipeManager {
    fn default() -> Self {
        Self::new()
    }
}

impl RecipeManager {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            dynamic_recipes: RwLock::new(Vec::new()),
        }
    }

    pub fn add_recipe(&self, recipe: DynamicRecipe) {
        let mut recipes = self
            .dynamic_recipes
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        recipes.push(recipe);
    }

    /// Removes the recipe of that id, `false` when there is none.
    pub fn remove_recipe(&self, id: &str) -> bool {
        let mut recipes = self
            .dynamic_recipes
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let before = recipes.len();
        recipes.retain(|recipe| recipe.recipe_id() != Some(id));
        recipes.len() != before
    }

    pub fn add_recipes(&self, new_recipes: impl IntoIterator<Item = DynamicRecipe>) {
        let mut recipes = self
            .dynamic_recipes
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        recipes.extend(new_recipes);
    }

    pub fn set_recipes(&self, new_recipes: Vec<DynamicRecipe>) {
        let mut recipes = self
            .dynamic_recipes
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *recipes = new_recipes;
    }

    pub fn clear(&self) {
        let mut recipes = self
            .dynamic_recipes
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        recipes.clear();
    }

    fn find_cooking<T>(
        &self,
        find: impl Fn(&OwnedCookingRecipe, CookingRecipeKind) -> Option<T>,
    ) -> Option<T> {
        self.dynamic_recipes
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .find_map(|recipe| {
                let DynamicRecipe::Cooking(recipe) = recipe else {
                    return None;
                };
                match recipe {
                    OwnedCookingRecipeType::Blasting(r) => find(r, CookingRecipeKind::Blasting),
                    OwnedCookingRecipeType::Smelting(r) => find(r, CookingRecipeKind::Smelting),
                    OwnedCookingRecipeType::Smoking(r) => find(r, CookingRecipeKind::Smoking),
                    OwnedCookingRecipeType::CampfireCooking(r) => {
                        find(r, CookingRecipeKind::CampfireCooking)
                    }
                }
            })
    }

    fn cooking(&self, item: &Item, kind: CookingRecipeKind) -> Option<OwnedCookingRecipe> {
        self.find_cooking(|recipe, of| {
            (of == kind && recipe.ingredient.match_item(item)).then(|| recipe.clone())
        })
    }

    fn cooking_experience(&self, id: &str) -> Option<f32> {
        self.find_cooking(|recipe, _| (recipe.recipe_id == id).then_some(recipe.experience))
    }

    pub fn get_dynamic_recipes_internal(&self) -> Vec<DynamicRecipe> {
        self.dynamic_recipes
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

impl RecipeProvider for RecipeManager {
    fn get_dynamic_recipes(&self) -> Vec<DynamicRecipe> {
        self.dynamic_recipes
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

/// Encodes the body of [`CUpdateRecipes`] for the built-in recipes and `dynamic_recipes`.
pub(crate) fn encode_update_recipes(
    dynamic_recipes: &[DynamicRecipe],
) -> Result<Vec<u8>, WritingError> {
    let item_sets = RecipePropertySet::ALL.map(|set| {
        let known_to_clients: BTreeSet<u16> = set
            .items(dynamic_recipes)
            .into_iter()
            .filter_map(|id| Some(Item::from_id(id)?.base().id))
            .collect();
        (set.id(), known_to_clients.into_iter().collect())
    });
    CUpdateRecipes::encode(&item_sets, dynamic_recipes)
}

#[cfg(test)]
mod tests {
    use puffkin_data::recipes::RecipeCategoryTypes;
    use puffkin_protocol::codec::recipe::{OwnedRecipeIngredient, OwnedRecipeResult};

    use super::*;

    #[test]
    fn cooks_added_recipes_of_the_right_kind() {
        let recipe = |id: &str, ingredient: &str, result: &str| OwnedCookingRecipe {
            recipe_id: id.to_owned(),
            category: RecipeCategoryTypes::Misc,
            group: None,
            show_notification: true,
            ingredient: OwnedRecipeIngredient::Simple(ingredient.to_owned()),
            cooking_time: 50,
            experience: 1.5,
            result: OwnedRecipeResult {
                item_id: result.to_owned(),
                count: 2,
                stack: None,
            },
        };
        let recipes = RecipeManager::new();
        for added in [
            OwnedCookingRecipeType::Smoking(recipe("a:smoke", "minecraft:stick", "stone")),
            OwnedCookingRecipeType::Smelting(recipe(
                "a:smelt",
                "minecraft:stick",
                "minecraft:coal",
            )),
            OwnedCookingRecipeType::Smelting(recipe("a:none", "minecraft:apple", "a:gone")),
        ] {
            recipes.add_recipe(DynamicRecipe::Cooking(added));
        }

        let find = |item, kind| recipes.cooking(item, kind).map(Cooking::Added);
        let smelting = find(&Item::STICK, CookingRecipeKind::Smelting).unwrap();
        assert_eq!((smelting.id(), smelting.time()), ("a:smelt", 50));
        let result = smelting.result();
        assert_eq!((result.item, result.item_count), (&Item::COAL, 2));
        assert_eq!(recipes.cooking_experience("a:smelt"), Some(1.5));

        assert!(find(&Item::STICK, CookingRecipeKind::Blasting).is_none());
        assert!(find(&Item::COAL, CookingRecipeKind::Smelting).is_none());
        let unknown = find(&Item::APPLE, CookingRecipeKind::Smelting).unwrap();
        assert!(unknown.result().is_empty());
    }
}
