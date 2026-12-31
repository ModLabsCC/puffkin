use super::AccessorExt;
use crate::puffkin::plugin::recipe::HostRecipeManagerWithStore;

use crate::RequireServer;
use crate::puffkin::plugin::recipe::{
    CookingRecipe as WitCookingRecipe, CookingType as WitCookingType, Host as RecipeHost,
    HostRecipeManager, Recipe as WitRecipe, RecipeManager as WitRecipeManager,
    ShapedRecipe as WitShapedRecipe, ShapelessRecipe as WitShapelessRecipe,
};
use crate::state::PluginHostState;
use convert::{
    RecipeReader, to_cooking_recipe, to_data_category, to_owned_ingredient, to_owned_result,
};
use puffkin_data::recipes::RecipeCategoryTypes;
use puffkin_protocol::codec::recipe::{DynamicRecipe, OwnedCookingRecipe, OwnedCraftingRecipe};
use puffkin_util::identifier::Identifier;
use wasmtime::component::{Accessor, HasSelf, Resource};

mod convert;

/// Runs `find` with the name as it is, because `register-shaped` and the like accept any, and then
/// with its namespace.
fn find_by_name<T>(name: &str, find: impl Fn(&str) -> Option<T>) -> Option<T> {
    find(name).or_else(|| find(&Identifier::parse(name).ok()?.to_string()))
}

impl RecipeHost for PluginHostState {}

impl HostRecipeManager for PluginHostState {
    fn list_recipes(&mut self, _res: Resource<WitRecipeManager>) -> wasmtime::Result<Vec<String>> {
        let ids = self.require_server()?.recipe_manager.recipe_ids();
        Ok(ids.into_iter().collect())
    }

    fn get_recipe(
        &mut self,
        _res: Resource<WitRecipeManager>,
        id: String,
    ) -> wasmtime::Result<Option<WitRecipe>> {
        let manager = &self.require_server()?.recipe_manager;
        let recipe = find_by_name(&id, |id| manager.recipe(id));
        recipe.map(|recipe| self.recipe(recipe)).transpose()
    }

    fn remove_recipe(
        &mut self,
        _res: Resource<WitRecipeManager>,
        id: String,
    ) -> wasmtime::Result<bool> {
        let manager = &self.require_server()?.recipe_manager;
        let remove = |id: &str| manager.remove_recipe(id).then_some(());
        Ok(find_by_name(&id, remove).is_some())
    }

    fn drop(&mut self, rep: Resource<WitRecipeManager>) -> wasmtime::Result<()> {
        self.drop(rep)
    }
}

impl HostRecipeManagerWithStore<PluginHostState> for HasSelf<PluginHostState> {
    async fn set_recipe(
        accessor: &Accessor<PluginHostState, Self>,
        _res: Resource<WitRecipeManager>,
        id: String,
        recipe: WitRecipe,
    ) -> wasmtime::Result<Result<(), String>> {
        let name = Identifier::parse(&id).map(|name| name.to_string());
        let read = RecipeReader::new(accessor)
            .read(name.clone().unwrap_or_default(), recipe)
            .await?;
        if name.is_err() {
            return Ok(Err(format!("\"{id}\" is no valid name for a recipe")));
        }
        match read {
            Ok(recipe) => {
                accessor.server()?.recipe_manager.replace_recipe(recipe);
                Ok(Ok(()))
            }
            Err(error) => Ok(Err(error)),
        }
    }

    async fn register_shaped(
        accessor: &Accessor<PluginHostState, Self>,
        _res: Resource<WitRecipeManager>,
        id: String,
        recipe: WitShapedRecipe,
    ) -> wasmtime::Result<()> {
        let result_stack = accessor.take_res(recipe.output)?;
        let result_stack = result_stack.lock().await;

        let category = recipe
            .category
            .map_or(RecipeCategoryTypes::Misc, to_data_category);

        let owned_recipe = OwnedCraftingRecipe::Shaped {
            recipe_id: Some(id),
            category,
            group: recipe.group,
            show_notification: recipe.show_notification.unwrap_or(true),
            key: recipe
                .key
                .into_iter()
                .map(|(k, ing)| (k.chars().next().unwrap_or(' '), to_owned_ingredient(ing)))
                .collect(),
            pattern: recipe.pattern,
            result: to_owned_result(&result_stack),
        };

        let server = accessor.server()?;
        server
            .recipe_manager
            .add_recipe(DynamicRecipe::Crafting(owned_recipe));
        Ok(())
    }

    async fn register_shapeless(
        accessor: &Accessor<PluginHostState, Self>,
        _res: Resource<WitRecipeManager>,
        id: String,
        recipe: WitShapelessRecipe,
    ) -> wasmtime::Result<()> {
        let result_stack = accessor.take_res(recipe.output)?;
        let result_stack = result_stack.lock().await;

        let category = recipe
            .category
            .map_or(RecipeCategoryTypes::Misc, to_data_category);

        let owned_recipe = OwnedCraftingRecipe::Shapeless {
            recipe_id: Some(id),
            category,
            group: recipe.group,
            show_notification: true,
            ingredients: recipe
                .ingredients
                .into_iter()
                .map(to_owned_ingredient)
                .collect(),
            result: to_owned_result(&result_stack),
        };

        let server = accessor.server()?;
        server
            .recipe_manager
            .add_recipe(DynamicRecipe::Crafting(owned_recipe));
        Ok(())
    }

    async fn register_cooking(
        accessor: &Accessor<PluginHostState, Self>,
        _res: Resource<WitRecipeManager>,
        id: String,
        station_type: WitCookingType,
        recipe: WitCookingRecipe,
    ) -> wasmtime::Result<()> {
        let result_stack = accessor.take_res(recipe.output)?;
        let result_stack = result_stack.lock().await;

        let category = recipe
            .category
            .map_or(RecipeCategoryTypes::Misc, to_data_category);

        let owned_cooking = OwnedCookingRecipe {
            recipe_id: id,
            category,
            group: recipe.group,
            show_notification: true,
            ingredient: to_owned_ingredient(recipe.ingredient),
            cooking_time: recipe.cooking_time as i32,
            experience: recipe.experience,
            result: to_owned_result(&result_stack),
        };

        let server = accessor.server()?;
        server
            .recipe_manager
            .add_recipe(to_cooking_recipe(station_type, owned_cooking));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use puffkin_core::server::RecipeManager;
    use std::sync::Arc;

    #[test]
    fn guest_drop_releases_recipe_manager_resource() {
        let mut state = PluginHostState::new();
        let manager = Arc::new(RecipeManager::new());
        let weak_manager = Arc::downgrade(&manager);
        let resource = state
            .add::<WitRecipeManager>(manager)
            .expect("insert recipe manager resource");
        let rep = resource.rep();

        HostRecipeManager::drop(&mut state, resource).expect("drop recipe manager resource");

        assert!(weak_manager.upgrade().is_none());
        assert!(
            state
                .get(&Resource::<WitRecipeManager>::new_borrow(rep))
                .is_err()
        );
    }
}
