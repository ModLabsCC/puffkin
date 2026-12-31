use std::sync::Arc;

use puffkin_protocol::codec::recipe::Recipes;

pub trait RecipeProvider: Send + Sync {
    fn recipes(&self) -> Arc<Recipes>;
}

/// The recipes of the game and these.
#[cfg(test)]
pub struct AddedRecipes(pub std::sync::Mutex<Vec<puffkin_protocol::codec::recipe::DynamicRecipe>>);

#[cfg(test)]
impl RecipeProvider for AddedRecipes {
    fn recipes(&self) -> Arc<Recipes> {
        Arc::new(Recipes {
            added: self.0.lock().unwrap().clone(),
            ..Default::default()
        })
    }
}

#[derive(Clone, Copy)]
pub enum GenericRecipe<'a> {
    Vanilla(&'a puffkin_data::recipes::CraftingRecipeTypes),
    Dynamic(&'a puffkin_protocol::codec::recipe::OwnedCraftingRecipe),
}

#[derive(Clone, Copy)]
pub enum IngredientRef<'a> {
    Vanilla(&'a puffkin_data::recipes::RecipeIngredientTypes),
    Dynamic(&'a puffkin_protocol::codec::recipe::OwnedRecipeIngredient),
}

impl IngredientRef<'_> {
    #[must_use]
    pub fn match_item(&self, item: &puffkin_data::item::Item) -> bool {
        match self {
            Self::Vanilla(v) => v.match_item(item),
            Self::Dynamic(d) => d.match_item(item),
        }
    }
}
