use std::collections::BTreeSet;
use std::sync::RwLock;

use puffkin_data::item::Item;
use puffkin_inventory::crafting::recipe_property_set::RecipePropertySet;
use puffkin_inventory::crafting::recipe_provider::RecipeProvider;
pub use puffkin_protocol::codec::recipe::DynamicRecipe;
use puffkin_protocol::java::client::play::CUpdateRecipes;
use puffkin_protocol::ser::WritingError;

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
