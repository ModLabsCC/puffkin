#[allow(clippy::wildcard_imports)]
use super::*;

impl JavaClient {
    #[allow(clippy::too_many_lines)]
    pub fn handle_place_recipe(
        &self,
        server: &Arc<Server>,
        player: &Arc<Player>,
        packet: &SPlaceRecipe,
    ) {
        use crate::net::java::recipe_helper::{
            GenericIngredient, StackedItemContents, test_clear_grid,
        };
        use puffkin_data::recipes::{CookingRecipeType, CraftingRecipeTypes};
        use puffkin_data::screen::WindowType;
        use puffkin_inventory::crafting::crafting_screen_handler::CraftingTableScreenHandler;
        use puffkin_inventory::crafting::recipe_provider::RecipeProvider;
        use puffkin_inventory::furnace_like::furnace_like_screen_handler::FurnaceLikeScreenHandler;
        use puffkin_inventory::player::player_screen_handler::PlayerScreenHandler;
        use puffkin_protocol::codec::recipe::{OwnedCookingRecipeType, OwnedCraftingRecipe};
        use puffkin_protocol::java::client::play::{
            CPlaceGhostRecipeDisplay, DisplayedRecipe, displayed_recipes,
        };

        let use_max = packet.use_max_items;

        let mut click_event = crate::plugin::api::events::player::player_recipe_book_click::PlayerRecipeBookClickEvent::new(
            player.clone(),
            format!("display_{}", packet.recipe_display_id.0),
            use_max,
        );
        click_event = server.plugin_manager.fire_blocking(server, click_event);
        if click_event.cancelled {
            return;
        }

        let recipes = server.recipe_manager.recipes();
        let Some((_, recipe)) =
            displayed_recipes(&recipes).find(|(id, _)| *id == packet.recipe_display_id.0)
        else {
            return;
        };

        let (window_id, window_type, grid_width, crafting_inv) = {
            let screen_handler_arc = player
                .current_screen_handler
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone();
            let handler = screen_handler_arc
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            // Vanilla `RecipeBookMenu`. What a plugin or a horse holds is not for the recipe book.
            let screen = handler.as_any();
            if !screen.is::<PlayerScreenHandler>()
                && !screen.is::<CraftingTableScreenHandler>()
                && !screen.is::<FurnaceLikeScreenHandler>()
            {
                return;
            }
            let window_id = handler.sync_id();
            let win_type = handler.window_type();
            match win_type {
                Some(WindowType::Crafting) => (
                    window_id,
                    win_type,
                    3usize,
                    handler.get_behaviour().slots[1].get_inventory(),
                ),
                None => (
                    window_id,
                    win_type,
                    2usize,
                    handler.get_behaviour().slots[1].get_inventory(),
                ),
                Some(WindowType::Furnace | WindowType::BlastFurnace | WindowType::Smoker) => (
                    window_id,
                    win_type,
                    1usize,
                    handler.get_behaviour().slots[0].get_inventory(),
                ),
                _ => return,
            }
        };

        let is_cooking_window = matches!(
            window_type,
            Some(WindowType::Furnace | WindowType::BlastFurnace | WindowType::Smoker)
        );
        let grid_size = if is_cooking_window {
            1
        } else {
            grid_width * grid_width
        };
        let mut ingredient_slots: Vec<Option<GenericIngredient<'_>>> = vec![None; grid_size];

        match &recipe {
            DisplayedRecipe::Cooking(recipe) => {
                let ingredient = match (window_type, recipe) {
                    (Some(WindowType::Furnace), CookingRecipeType::Smelting(r))
                    | (Some(WindowType::BlastFurnace), CookingRecipeType::Blasting(r))
                    | (Some(WindowType::Smoker), CookingRecipeType::Smoking(r)) => &r.ingredient,
                    _ => return,
                };
                ingredient_slots[0] = Some(GenericIngredient::Vanilla(ingredient));
            }
            DisplayedRecipe::AddedCooking(recipe) => {
                let ingredient = match (window_type, recipe) {
                    (Some(WindowType::Furnace), OwnedCookingRecipeType::Smelting(r))
                    | (Some(WindowType::BlastFurnace), OwnedCookingRecipeType::Blasting(r))
                    | (Some(WindowType::Smoker), OwnedCookingRecipeType::Smoking(r)) => {
                        &r.ingredient
                    }
                    _ => return,
                };
                ingredient_slots[0] = Some(GenericIngredient::Dynamic(ingredient));
            }
            _ if is_cooking_window => return,
            DisplayedRecipe::Crafting(recipe) => match recipe {
                CraftingRecipeTypes::CraftingShaped { pattern, key, .. } => {
                    for (row, row_str) in pattern.iter().enumerate() {
                        for (col, ch) in row_str.chars().enumerate() {
                            if ch != ' '
                                && let Some(ing) =
                                    key.iter().find_map(|(k, v)| (*k == ch).then_some(v))
                                && row * grid_width + col < grid_size
                            {
                                ingredient_slots[row * grid_width + col] =
                                    Some(GenericIngredient::Vanilla(ing));
                            }
                        }
                    }
                }
                CraftingRecipeTypes::CraftingShapeless { ingredients, .. } => {
                    for (i, ing) in ingredients.iter().enumerate().take(grid_size) {
                        ingredient_slots[i] = Some(GenericIngredient::Vanilla(ing));
                    }
                }
                CraftingRecipeTypes::CraftingTransmute {
                    input,
                    material,
                    material_count,
                    ..
                } => {
                    let needed_materials = usize::from(material_count.0.max(1));
                    if grid_size > needed_materials {
                        ingredient_slots[0] = Some(GenericIngredient::Vanilla(input));
                        for slot in ingredient_slots.iter_mut().skip(1).take(needed_materials) {
                            *slot = Some(GenericIngredient::Vanilla(material));
                        }
                    }
                }
                _ => return,
            },
            DisplayedRecipe::AddedCrafting(recipe) => match recipe {
                OwnedCraftingRecipe::Shaped { pattern, key, .. } => {
                    for (row, row_str) in pattern.iter().enumerate() {
                        for (col, ch) in row_str.chars().enumerate() {
                            if ch != ' '
                                && let Some((_, ing)) = key.iter().find(|(k, _)| *k == ch)
                                && row * grid_width + col < grid_size
                            {
                                ingredient_slots[row * grid_width + col] =
                                    Some(GenericIngredient::Dynamic(ing));
                            }
                        }
                    }
                }

                OwnedCraftingRecipe::Shapeless { ingredients, .. } => {
                    for (i, ing) in ingredients.iter().enumerate().take(grid_size) {
                        ingredient_slots[i] = Some(GenericIngredient::Dynamic(ing));
                    }
                }
            },
        }

        // From here on vanilla `ServerPlaceRecipe`
        let grid: Vec<ItemStack> = (0..grid_size).map(|i| crafting_inv.get_stack(i)).collect();
        if !player.is_creative() && !test_clear_grid(&player.inventory, &grid) {
            return;
        }
        let clear_grid = || {
            for i in 0..grid_size {
                let stack = crafting_inv.remove_stack(i);
                if !stack.is_empty() {
                    player.inventory.offer(stack, false, player.as_ref());
                }
            }
        };
        let send_content_updates = || {
            let screen_handler_arc = player
                .current_screen_handler
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone();
            screen_handler_arc
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .send_content_updates();
        };

        let ingredients: Vec<GenericIngredient<'_>> =
            ingredient_slots.iter().flatten().copied().collect();
        let mut stacks = player
            .inventory
            .main_inventory
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .to_vec();
        stacks.extend_from_slice(&grid);
        let available = StackedItemContents::new(&ingredients, &stacks);
        let biggest_craftable = available.biggest_craftable();
        if biggest_craftable == 0 {
            clear_grid();
            self.try_send_packet(&CPlaceGhostRecipeDisplay::new(window_id, &recipe));
            send_content_updates();
            return;
        }

        // Another click on a recipe that is already in the grid adds one more.
        let recipe_matches = ingredient_slots
            .iter()
            .zip(&grid)
            .all(|(ingredient, stack)| {
                ingredient.as_ref().map_or_else(
                    || stack.is_empty(),
                    |ingredient| !stack.is_empty() && ingredient.matches(stack),
                )
            });
        let placed = || {
            ingredient_slots
                .iter()
                .zip(&grid)
                .filter_map(|(ingredient, stack)| {
                    Some(stack.item_count / ingredient.as_ref()?.count().max(1))
                })
        };
        if recipe_matches && placed().any(|placed| placed >= biggest_craftable) {
            return;
        }
        let amount_to_craft = if use_max {
            biggest_craftable
        } else if recipe_matches {
            placed().min().map_or(1, |placed| placed + 1)
        } else {
            1
        };
        let Some(picked) = available.pick(amount_to_craft) else {
            return;
        };

        clear_grid();
        // Fill each grid slot with exactly what `amount_to_craft` results take.
        let slots = ingredient_slots.iter().enumerate();
        let slots = slots.filter_map(|(slot, ingredient)| Some((slot, ingredient.as_ref()?)));
        for ((slot, ingredient), item) in slots.zip(picked) {
            let count = amount_to_craft * ingredient.count();
            let taken = available.take(&player.inventory, item, count);
            if !taken.is_empty() {
                crafting_inv.set_stack(slot, taken);
            }
        }
        send_content_updates();
    }
}
