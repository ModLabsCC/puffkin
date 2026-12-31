//! The recipes of the game, of data packs and of plugins.

use std::borrow::Cow;

use puffkin_data::{
    item::Item, item_stack::ItemStack, recipes::RecipeCategoryTypes, trim_pattern::TrimPattern,
};
use puffkin_protocol::codec::recipe::{
    DynamicRecipe, IngredientComponents, OwnedCookingRecipe, OwnedCookingRecipeType,
    OwnedCraftingRecipe, OwnedRecipeIngredient, OwnedRecipeResult, OwnedSmithingTransformRecipe,
    OwnedSmithingTrimRecipe, OwnedStonecutterRecipe, StackIngredient,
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

/// Clients read the progress of a furnace as a short.
const MAX_COOKING_TIME: i32 = i16::MAX as i32;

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
        recipe_category::FOOD => RecipeCategoryTypes::Food,
        recipe_category::BLOCKS => RecipeCategoryTypes::Blocks,
        _ => RecipeCategoryTypes::Misc,
    }
}

const fn category_id(category: &RecipeCategoryTypes) -> u32 {
    match category {
        RecipeCategoryTypes::Building => recipe_category::BUILDING,
        RecipeCategoryTypes::Restone => recipe_category::REDSTONE,
        RecipeCategoryTypes::Equipment => recipe_category::EQUIPMENT,
        RecipeCategoryTypes::Misc => recipe_category::MISC,
        RecipeCategoryTypes::Food => recipe_category::FOOD,
        RecipeCategoryTypes::Blocks => recipe_category::BLOCKS,
    }
}

fn parse(recipe: &Recipe, stack: ItemStack) -> Result<DynamicRecipe> {
    let id = convert::qualified(convert::str_of(&recipe.key)?).into_owned();
    let group = convert::str_of(&recipe.group)?;
    let group = (!group.is_empty()).then(|| group.to_owned());
    let result = OwnedRecipeResult {
        item_id: convert::qualified(stack.item.registry_key).into_owned(),
        count: stack.item_count,
        stack: (!stack.patch.is_empty()).then_some(stack),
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
        recipe_type::SMELTING
        | recipe_type::BLASTING
        | recipe_type::SMOKING
        | recipe_type::CAMPFIRE_COOKING => {
            let [ingredient] = exactly(ingredients)?;
            if !(0..=MAX_COOKING_TIME).contains(&recipe.cooking_time) {
                return Err(Error::invalid("a cooking time out of range"));
            }
            let cooking = OwnedCookingRecipe {
                recipe_id: id,
                category: category(recipe.category),
                group,
                show_notification: true,
                ingredient,
                cooking_time: recipe.cooking_time,
                experience: recipe.experience,
                result,
            };
            DynamicRecipe::Cooking(match recipe.recipe_type {
                recipe_type::SMELTING => OwnedCookingRecipeType::Smelting(cooking),
                recipe_type::BLASTING => OwnedCookingRecipeType::Blasting(cooking),
                recipe_type::SMOKING => OwnedCookingRecipeType::Smoking(cooking),
                _ => OwnedCookingRecipeType::CampfireCooking(cooking),
            })
        }
        recipe_type::STONECUTTING => {
            let [ingredient] = exactly(ingredients)?;
            DynamicRecipe::Stonecutting(OwnedStonecutterRecipe {
                recipe_id: id,
                group,
                ingredient,
                result,
            })
        }
        recipe_type::SMITHING_TRANSFORM => {
            let [template, base, addition] = exactly(ingredients)?;
            DynamicRecipe::SmithingTransform(OwnedSmithingTransformRecipe {
                recipe_id: id,
                template: Some(template),
                base,
                addition: Some(addition),
                result: stack_of(&result),
            })
        }
        recipe_type::SMITHING_TRIM => {
            let [template, base, addition] = exactly(ingredients)?;
            DynamicRecipe::SmithingTrim(OwnedSmithingTrimRecipe {
                recipe_id: id,
                template,
                base,
                addition,
                pattern: TrimPattern::from_name(convert::str_of(&recipe.trim_pattern)?)
                    .ok_or_else(|| Error::invalid("no such trim pattern"))?,
            })
        }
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

/// The kind and key of each choice of an ingredient.
type Choices<'a> = Vec<(u32, Cow<'a, str>)>;

fn choices(ingredient: &OwnedRecipeIngredient) -> Choices<'_> {
    match ingredient {
        OwnedRecipeIngredient::Simple(id) => vec![(choice_kind::ITEM, id.into())],
        OwnedRecipeIngredient::Tagged(tag) => {
            let tag = tag.strip_prefix('#').unwrap_or(tag);
            vec![(choice_kind::TAG, tag.into())]
        }
        OwnedRecipeIngredient::OneOf(ids) => ids
            .iter()
            .map(|id| (choice_kind::ITEM, id.into()))
            .collect(),
        OwnedRecipeIngredient::Stack(stack) => match &stack.components {
            Some(IngredientComponents::Exact(stacks)) => stacks
                .iter()
                .map(|stack| (choice_kind::STACK, items::text(stack).into()))
                .collect(),
            _ => choices(&stack.items),
        },
    }
}

const fn cooking_parts(recipe: &OwnedCookingRecipeType) -> (u32, &OwnedCookingRecipe) {
    match recipe {
        OwnedCookingRecipeType::Smelting(recipe) => (recipe_type::SMELTING, recipe),
        OwnedCookingRecipeType::Blasting(recipe) => (recipe_type::BLASTING, recipe),
        OwnedCookingRecipeType::Smoking(recipe) => (recipe_type::SMOKING, recipe),
        OwnedCookingRecipeType::CampfireCooking(recipe) => (recipe_type::CAMPFIRE_COOKING, recipe),
    }
}

fn empty_record(id: &str) -> Recipe {
    Recipe {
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
    }
}

/// `choices` as the interface has them, which only borrows their keys.
fn borrowed(choices: &Choices<'_>) -> Vec<RecipeChoice> {
    let choice = |(kind, key): &(u32, Cow<'_, str>)| RecipeChoice {
        kind: *kind,
        key: Str::new(key),
    };
    choices.iter().map(choice).collect()
}

impl GameServer {
    fn recipe_id(id: &str) -> Cow<'_, str> {
        convert::qualified(id)
    }

    fn find_recipe(&self, id: &str) -> Option<DynamicRecipe> {
        self.server.recipe_manager.recipe(&Self::recipe_id(id))
    }

    fn list_recipes(&self, out: &mut dyn FnMut(&Str)) {
        for id in &self.server.recipe_manager.recipe_ids() {
            out(&Str::new(id));
        }
    }

    fn write_recipe(&self, id: &str, recipe: &DynamicRecipe, out: &mut dyn FnMut(&Recipe)) {
        let mut info = empty_record(id);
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
            DynamicRecipe::Cooking(cooking) => {
                let (kind, recipe) = cooking_parts(cooking);
                info.recipe_type = kind;
                info.category = category_id(&recipe.category);
                info.group = Str::new(recipe.group.as_deref().unwrap_or_default());
                info.experience = recipe.experience;
                info.cooking_time = recipe.cooking_time;
                inputs.push(choices(&recipe.ingredient));
                stack_of(&recipe.result)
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
            DynamicRecipe::SmithingTrim(recipe) => {
                info.recipe_type = recipe_type::SMITHING_TRIM;
                info.trim_pattern = Str::new(recipe.pattern.asset_id());
                inputs.extend([&recipe.template, &recipe.base, &recipe.addition].map(choices));
                ItemStack::EMPTY.clone()
            }
            DynamicRecipe::Brewing(_) | DynamicRecipe::SpecialCrafting(_) => {
                out(&info);
                return;
            }
        };
        let key_choices: Vec<_> = keys.iter().map(|(_, choices)| borrowed(choices)).collect();
        let keys: Vec<PatternKey> = keys
            .iter()
            .zip(&key_choices)
            .map(|((symbol, _), choices)| PatternKey {
                symbol: u32::from(*symbol),
                ingredient: RecipeIngredient {
                    choices: Items::new(choices),
                },
            })
            .collect();
        let inputs: Vec<_> = inputs.iter().map(borrowed).collect();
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
        self.list_recipes(out);
        Ok(())
    }

    fn info(&self, _: &Caller<'_>, key: &str, out: &mut dyn FnMut(&Recipe)) -> Result<()> {
        let recipe = self
            .find_recipe(key)
            .ok_or_else(|| Error::not_found("no such recipe"))?;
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
        self.game.list_recipes(out);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use puffkin_data::data_component_impl::CustomNameImpl;
    use puffkin_util::text::TextComponent;

    use super::*;

    #[test]
    fn exact_choices_keep_their_text() {
        let stacks: Vec<_> = ["First", "Second"]
            .into_iter()
            .map(|name| {
                let mut stack = ItemStack::new(1, &Item::STICK);
                stack.set_data_component(CustomNameImpl {
                    name: TextComponent::text(name),
                });
                stack
            })
            .collect();
        let ingredient = OwnedRecipeIngredient::Stack(Box::new(StackIngredient {
            items: OwnedRecipeIngredient::Simple("minecraft:stick".to_owned()),
            count: 1,
            components: Some(IngredientComponents::Exact(stacks.clone())),
        }));
        let choices = choices(&ingredient);
        let read: Vec<_> = borrowed(&choices)
            .iter()
            .filter_map(|choice| convert::snbt_compound(convert::str_of(&choice.key).ok()?).ok())
            .filter_map(|nbt| items::from_nbt(&nbt).ok())
            .collect();
        assert_eq!(read.len(), stacks.len());
        for (read, stack) in read.iter().zip(&stacks) {
            assert!(read.are_items_and_components_equal(stack));
        }
    }
}
