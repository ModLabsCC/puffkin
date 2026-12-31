//! Recipes plugins add. Data packs' recipes count as added ones too, the game's own don't.

use std::borrow::Cow;

use puffkin_data::{item::Item, item_stack::ItemStack, recipes::RecipeCategoryTypes};
use puffkin_inventory::crafting::recipe_provider::RecipeProvider;
use puffkin_protocol::codec::recipe::{
    DynamicRecipe, IngredientComponents, OwnedCraftingRecipe, OwnedRecipeIngredient,
    OwnedRecipeResult, OwnedSmithingTransformRecipe, OwnedStonecutterRecipe, StackIngredient,
};
use soulshale_abi::{
    Items, Str, Uuid,
    recipes::{
        PatternKey, Recipe, RecipeChoice, RecipeIngredient, choice_kind, recipe_category,
        recipe_type,
    },
};
use soulshale_plugin_host::api::{self, Caller, Error, Result};

use crate::{convert, items, server::GameServer, world::WorldView};

fn ingredient(raw: &RecipeIngredient) -> Result<OwnedRecipeIngredient> {
    let mut names = Vec::new();
    let mut exact = Vec::new();
    for choice in convert::items_of(&raw.choices)? {
        let key = convert::str_of(&choice.key)?;
        names.push(match choice.kind {
            choice_kind::ITEM => convert::qualified(key).into_owned(),
            choice_kind::TAG => {
                return Ok(OwnedRecipeIngredient::Tagged(
                    convert::qualified(key).into_owned(),
                ));
            }
            choice_kind::STACK => {
                let stack = items::from_nbt(&convert::snbt_compound(key)?)?;
                let name = stack.item.full_name().into_owned();
                exact.push(stack);
                name
            }
            _ => return Err(Error::invalid("no such recipe choice")),
        });
    }
    let items = match names.len() {
        0 => return Err(Error::invalid("an ingredient without choices")),
        1 => OwnedRecipeIngredient::Simple(names.remove(0)),
        _ => OwnedRecipeIngredient::OneOf(names),
    };
    if exact.is_empty() {
        return Ok(items);
    }
    Ok(OwnedRecipeIngredient::Stack(Box::new(StackIngredient {
        items,
        count: 1,
        components: Some(IngredientComponents::Exact(exact)),
    })))
}

const fn category(category: u32) -> RecipeCategoryTypes {
    match category {
        recipe_category::BUILDING => RecipeCategoryTypes::Building,
        recipe_category::REDSTONE => RecipeCategoryTypes::Restone,
        recipe_category::EQUIPMENT => RecipeCategoryTypes::Equipment,
        _ => RecipeCategoryTypes::Misc,
    }
}

const fn category_id(category: &RecipeCategoryTypes) -> u32 {
    match category {
        RecipeCategoryTypes::Building => recipe_category::BUILDING,
        RecipeCategoryTypes::Restone => recipe_category::REDSTONE,
        RecipeCategoryTypes::Equipment => recipe_category::EQUIPMENT,
        _ => recipe_category::MISC,
    }
}

fn parse(recipe: &Recipe, stack: ItemStack) -> Result<DynamicRecipe> {
    let id = convert::qualified(convert::str_of(&recipe.key)?).into_owned();
    let group = convert::str_of(&recipe.group)?;
    let group = (!group.is_empty()).then(|| group.to_owned());
    let plain = stack.patch.is_empty();
    let result = OwnedRecipeResult {
        item_id: convert::qualified(stack.item.registry_key).into_owned(),
        count: stack.item_count,
        stack: (!plain).then_some(stack),
    };
    let ingredients = convert::items_of(&recipe.ingredients)?
        .iter()
        .map(ingredient)
        .collect::<Result<Vec<_>>>()?;
    Ok(match recipe.recipe_type {
        recipe_type::SHAPED => DynamicRecipe::Crafting(OwnedCraftingRecipe::Shaped {
            recipe_id: Some(id),
            category: category(recipe.category),
            group,
            show_notification: recipe.show_notification != 0,
            key: convert::items_of(&recipe.keys)?
                .iter()
                .map(|key| {
                    let symbol = char::from_u32(key.symbol)
                        .ok_or_else(|| Error::invalid("no such symbol"))?;
                    Ok((symbol, ingredient(&key.ingredient)?))
                })
                .collect::<Result<_>>()?,
            pattern: convert::items_of(&recipe.pattern)?
                .iter()
                .map(|row| convert::str_of(row).map(str::to_owned))
                .collect::<Result<_>>()?,
            result,
        }),
        recipe_type::SHAPELESS => DynamicRecipe::Crafting(OwnedCraftingRecipe::Shapeless {
            recipe_id: Some(id),
            category: category(recipe.category),
            group,
            show_notification: true,
            ingredients,
            result,
        }),
        recipe_type::STONECUTTING if plain => {
            let [ingredient] = exactly(ingredients)?;
            DynamicRecipe::Stonecutting(OwnedStonecutterRecipe {
                recipe_id: id,
                group,
                ingredient,
                result,
            })
        }
        recipe_type::SMITHING_TRANSFORM if plain => {
            let [template, base, addition] = exactly(ingredients)?;
            DynamicRecipe::SmithingTransform(OwnedSmithingTransformRecipe {
                recipe_id: id,
                template: Some(template),
                base,
                addition: Some(addition),
                result: stack_of(&result),
            })
        }
        // Furnaces and brewing stands of the server only know the game's own recipes
        _ => return Err(Error::unsupported()),
    })
}

fn stack_of(result: &OwnedRecipeResult) -> ItemStack {
    result.stack.clone().unwrap_or_else(|| {
        let name = result.item_id.strip_prefix("minecraft:");
        Item::from_registry_key(name.unwrap_or(&result.item_id)).map_or_else(
            || ItemStack::EMPTY.clone(),
            |item| ItemStack::new(result.count, item),
        )
    })
}

fn exactly<const N: usize>(
    ingredients: Vec<OwnedRecipeIngredient>,
) -> Result<[OwnedRecipeIngredient; N]> {
    ingredients
        .try_into()
        .map_err(|_| Error::invalid("a wrong number of ingredients"))
}

/// An ingredient's choices, as [`RecipeIngredient`] borrows them.
fn choices(ingredient: &OwnedRecipeIngredient) -> Vec<RecipeChoice> {
    let choice = |kind, key: &str| RecipeChoice {
        kind,
        key: Str::new(key),
    };
    match ingredient {
        OwnedRecipeIngredient::Simple(id) => vec![choice(choice_kind::ITEM, id)],
        OwnedRecipeIngredient::Tagged(tag) => vec![choice(
            choice_kind::TAG,
            tag.strip_prefix('#').unwrap_or(tag),
        )],
        OwnedRecipeIngredient::OneOf(ids) => {
            ids.iter().map(|id| choice(choice_kind::ITEM, id)).collect()
        }
        OwnedRecipeIngredient::Stack(stack) => match &stack.components {
            Some(IngredientComponents::Exact(stacks)) => stacks
                .iter()
                .map(|stack| choice(choice_kind::STACK, &items::text(stack)))
                .collect(),
            _ => choices(&stack.items),
        },
    }
}

impl GameServer {
    fn recipe_id(id: &str) -> Cow<'_, str> {
        convert::qualified(id)
    }

    fn find_recipe(&self, id: &str) -> Option<DynamicRecipe> {
        let id = Self::recipe_id(id);
        let recipes = self.server.recipe_manager.recipes();
        recipes
            .added
            .iter()
            .find(|recipe| recipe.recipe_id() == Some(&*id))
            .cloned()
    }

    fn write_recipe(&self, id: &str, recipe: &DynamicRecipe, out: &mut dyn FnMut(&Recipe)) {
        let mut info = Recipe {
            size: convert::size_of::<Recipe>(),
            key: Str::new(id),
            recipe_type: recipe_type::UNKNOWN,
            category: recipe_category::UNKNOWN,
            group: Str::new(""),
            result: 0,
            pattern: Items::new(&[]),
            keys: Items::new(&[]),
            ingredients: Items::new(&[]),
            experience: 0.0,
            cooking_time: 0,
            show_notification: false.into(),
            trim_pattern: Str::new(""),
        };
        let (mut rows, mut keys, mut inputs) = (Vec::new(), Vec::new(), Vec::new());
        let result = match recipe {
            DynamicRecipe::Crafting(OwnedCraftingRecipe::Shaped {
                category,
                group,
                show_notification,
                key,
                pattern,
                result,
                ..
            }) => {
                info.recipe_type = recipe_type::SHAPED;
                info.category = category_id(category);
                info.group = Str::new(group.as_deref().unwrap_or_default());
                info.show_notification = (*show_notification).into();
                rows.extend(pattern.iter().map(|row| Str::new(row)));
                keys.extend(key.iter().map(|(symbol, of)| (*symbol, choices(of))));
                stack_of(result)
            }
            DynamicRecipe::Crafting(OwnedCraftingRecipe::Shapeless {
                category,
                group,
                ingredients,
                result,
                ..
            }) => {
                info.recipe_type = recipe_type::SHAPELESS;
                info.category = category_id(category);
                info.group = Str::new(group.as_deref().unwrap_or_default());
                inputs.extend(ingredients.iter().map(choices));
                stack_of(result)
            }
            DynamicRecipe::Stonecutting(recipe) => {
                info.recipe_type = recipe_type::STONECUTTING;
                info.group = Str::new(recipe.group.as_deref().unwrap_or_default());
                inputs.push(choices(&recipe.ingredient));
                stack_of(&recipe.result)
            }
            DynamicRecipe::SmithingTransform(recipe) => {
                info.recipe_type = recipe_type::SMITHING_TRANSFORM;
                let parts = [
                    recipe.template.as_ref(),
                    Some(&recipe.base),
                    recipe.addition.as_ref(),
                ];
                inputs.extend(parts.map(|part| part.map(choices).unwrap_or_default()));
                recipe.result.clone()
            }
            _ => {
                out(&info);
                return;
            }
        };
        let keys: Vec<PatternKey> = keys
            .iter()
            .map(|(symbol, choices)| PatternKey {
                symbol: u32::from(*symbol),
                ingredient: RecipeIngredient {
                    choices: Items::new(choices),
                },
            })
            .collect();
        let inputs: Vec<RecipeIngredient> = inputs
            .iter()
            .map(|choices| RecipeIngredient {
                choices: Items::new(choices),
            })
            .collect();
        info.pattern = Items::new(&rows);
        info.keys = Items::new(&keys);
        info.ingredients = Items::new(&inputs);
        // The caller copies the stack during the call
        info.result = self.stacks.add(result);
        out(&info);
        self.stacks.release(info.result);
    }
}

impl api::RecipesGlobal for GameServer {
    fn list(&self, _: &Caller<'_>, out: &mut dyn FnMut(&Str)) -> Result<()> {
        for recipe in &self.server.recipe_manager.recipes().added {
            if let Some(id) = recipe.recipe_id() {
                out(&Str::new(id));
            }
        }
        Ok(())
    }

    fn info(&self, _: &Caller<'_>, key: &str, out: &mut dyn FnMut(&Recipe)) -> Result<()> {
        let recipe = self
            .find_recipe(key)
            .ok_or_else(|| Error::not_found("no such recipe was added"))?;
        self.write_recipe(&Self::recipe_id(key), &recipe, out);
        Ok(())
    }

    fn add(&self, _: &Caller<'_>, recipe: &Recipe) -> Result<bool> {
        if self.find_recipe(convert::str_of(&recipe.key)?).is_some() {
            return Ok(false);
        }
        let recipe = parse(recipe, self.stacks.get(recipe.result)?)?;
        self.server.recipe_manager.add_recipe(recipe);
        Ok(true)
    }

    fn remove(&self, _: &Caller<'_>, key: &str) -> Result<bool> {
        let id = Self::recipe_id(key);
        Ok(self.server.recipe_manager.remove_recipe(&id))
    }
}

/// The server unlocks every recipe for every player.
impl api::RecipesWrite for WorldView {
    fn discover(&mut self, player: Uuid, _: &str, _: bool) -> Result<bool> {
        self.player(player)?;
        Ok(false)
    }
}

impl api::RecipesRead for WorldView {
    fn discovered(&self, player: Uuid, out: &mut dyn FnMut(&Str)) -> Result<()> {
        self.player(player)?;
        for recipe in &self.game.server.recipe_manager.recipes().added {
            if let Some(id) = recipe.recipe_id() {
                out(&Str::new(id));
            }
        }
        Ok(())
    }
}
