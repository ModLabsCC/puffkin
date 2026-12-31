//! Recipes as plugins see them, and the other way round.

use std::slice;
use std::sync::Arc;

use puffkin_core::data::datapack::recipe_loader::shrink;
use puffkin_data::{
    item::Item, item_stack::ItemStack, potion::Potion, recipes::RecipeCategoryTypes,
    trim_pattern::TrimPattern,
};
use puffkin_inventory::crafting::crafting_screen_handler::RecipeResult;
use puffkin_protocol::codec::recipe::{
    DynamicRecipe, IngredientComponents, OwnedBrewingRecipe, OwnedCookingRecipe,
    OwnedCookingRecipeType, OwnedCraftingRecipe, OwnedRecipeIngredient, OwnedRecipeResult,
    OwnedSmithingTransformRecipe, OwnedSmithingTrimRecipe, OwnedStonecutterRecipe, StackIngredient,
};
use tokio::sync::Mutex;
use wasmtime::component::{Accessor, HasSelf, Resource};

use crate::{
    AccessorExt,
    puffkin::plugin::{
        item_stack::ItemStack as ItemStackHandle,
        recipe::{
            BrewingInputs, CookingInput, CookingType, Ingredient, NeededComponents, Recipe,
            RecipeCategory, RecipeInput, RecipeKind, ShapedInputs, SmithingInputs,
            SmithingTrimInputs,
        },
    },
    state::PluginHostState,
};

const MAX_COUNT: u8 = 99;
const MAX_SHAPELESS_INGREDIENTS: usize = 9;
/// Clients read the progress of a furnace as a short.
const MAX_COOKING_TIME: u32 = i16::MAX as u32;

pub(super) const fn to_data_category(category: RecipeCategory) -> RecipeCategoryTypes {
    match category {
        RecipeCategory::Building => RecipeCategoryTypes::Building,
        RecipeCategory::Redstone => RecipeCategoryTypes::Restone,
        RecipeCategory::Equipment => RecipeCategoryTypes::Equipment,
        RecipeCategory::Misc => RecipeCategoryTypes::Misc,
        RecipeCategory::Food => RecipeCategoryTypes::Food,
        RecipeCategory::Blocks => RecipeCategoryTypes::Blocks,
    }
}

const fn to_wit_category(category: &RecipeCategoryTypes) -> RecipeCategory {
    match category {
        RecipeCategoryTypes::Building => RecipeCategory::Building,
        RecipeCategoryTypes::Restone => RecipeCategory::Redstone,
        RecipeCategoryTypes::Equipment => RecipeCategory::Equipment,
        RecipeCategoryTypes::Misc => RecipeCategory::Misc,
        RecipeCategoryTypes::Food => RecipeCategory::Food,
        RecipeCategoryTypes::Blocks => RecipeCategory::Blocks,
    }
}

pub(super) fn to_owned_ingredient(ingredient: Ingredient) -> OwnedRecipeIngredient {
    match ingredient {
        Ingredient::Item(id) => OwnedRecipeIngredient::Simple(id),
        Ingredient::Tag(tag) => OwnedRecipeIngredient::Tagged(tag),
        Ingredient::OneOf(items) => OwnedRecipeIngredient::OneOf(items),
    }
}

pub(super) const fn to_cooking_recipe(
    station: CookingType,
    recipe: OwnedCookingRecipe,
) -> DynamicRecipe {
    DynamicRecipe::Cooking(match station {
        CookingType::Smelting => OwnedCookingRecipeType::Smelting(recipe),
        CookingType::Blasting => OwnedCookingRecipeType::Blasting(recipe),
        CookingType::Smoking => OwnedCookingRecipeType::Smoking(recipe),
        CookingType::Campfire => OwnedCookingRecipeType::CampfireCooking(recipe),
    })
}

pub(super) fn to_owned_result(stack: &ItemStack) -> OwnedRecipeResult {
    OwnedRecipeResult {
        item_id: stack.item.full_name().into_owned(),
        count: stack.item_count,
        stack: Some(stack.clone()),
    }
}

/// Reads the recipe of a plugin. It goes on after a mistake, because the plugin gave away all of
/// its stacks and they have to leave the table.
pub(super) struct RecipeReader<'a> {
    accessor: &'a Accessor<PluginHostState, HasSelf<PluginHostState>>,
    error: Option<String>,
}

/// Whether the items exist.
pub(super) fn check_ingredient(items: &OwnedRecipeIngredient) -> Result<(), String> {
    let names = match items {
        OwnedRecipeIngredient::Simple(name) => slice::from_ref(name),
        OwnedRecipeIngredient::OneOf(names) if names.is_empty() => {
            return Err("an input has no items".to_owned());
        }
        OwnedRecipeIngredient::OneOf(names) => names,
        _ => &[],
    };
    names
        .iter()
        .find(|name| Item::from_registry_key(name).is_none())
        .map_or(Ok(()), |name| Err(format!("there is no item \"{name}\"")))
}

impl<'a> RecipeReader<'a> {
    pub const fn new(accessor: &'a Accessor<PluginHostState, HasSelf<PluginHostState>>) -> Self {
        Self {
            accessor,
            error: None,
        }
    }

    fn check(&mut self, is_valid: bool, error: impl FnOnce() -> String) {
        if !is_valid && self.error.is_none() {
            self.error = Some(error());
        }
    }

    async fn stack(&self, stack: Resource<ItemStackHandle>) -> wasmtime::Result<ItemStack> {
        Ok(self.accessor.take_res(stack)?.lock().await.clone())
    }

    async fn input(&mut self, input: RecipeInput) -> wasmtime::Result<OwnedRecipeIngredient> {
        let items = to_owned_ingredient(input.items);
        if let Err(error) = check_ingredient(&items) {
            self.check(false, || error);
        }
        let count = input.count;
        self.check((1..=MAX_COUNT).contains(&count), || {
            format!("an input takes 1 to {MAX_COUNT} items, not {count}")
        });
        let components = match input.components {
            None => None,
            Some(NeededComponents::AtLeast(stack)) => {
                Some(IngredientComponents::Of(self.stack(stack).await?))
            }
            Some(NeededComponents::Exactly(stacks)) => {
                self.check(!stacks.is_empty(), || {
                    "an input has no stacks to compare with".to_owned()
                });
                let mut exact = Vec::with_capacity(stacks.len());
                for stack in stacks {
                    exact.push(self.stack(stack).await?);
                }
                Some(IngredientComponents::Exact(exact))
            }
        };
        if count == 1 && components.is_none() {
            return Ok(items);
        }
        Ok(OwnedRecipeIngredient::Stack(Box::new(StackIngredient {
            items,
            count,
            components,
        })))
    }

    async fn optional_input(
        &mut self,
        input: Option<RecipeInput>,
    ) -> wasmtime::Result<Option<OwnedRecipeIngredient>> {
        match input {
            Some(input) => Ok(Some(self.input(input).await?)),
            None => Ok(None),
        }
    }

    async fn output(
        &mut self,
        output: Option<Resource<ItemStackHandle>>,
        is_needed: bool,
    ) -> wasmtime::Result<ItemStack> {
        let output = match output {
            Some(output) => self.stack(output).await?,
            None => ItemStack::EMPTY.clone(),
        };
        self.check(!is_needed || !output.is_empty(), || {
            "the recipe has no output".to_owned()
        });
        self.check(output.item_count <= output.get_max_stack_size(), || {
            "the output is more than one stack".to_owned()
        });
        Ok(output)
    }

    async fn shaped(
        &mut self,
        inputs: ShapedInputs,
    ) -> wasmtime::Result<(Vec<String>, Vec<(char, OwnedRecipeIngredient)>)> {
        let rows: Vec<_> = inputs.pattern.iter().map(String::as_str).collect();
        let pattern = shrink(&rows);
        self.check(pattern.is_some(), || {
            "a pattern needs one to three rows of the same length, up to three characters long"
                .to_owned()
        });
        let mut key = Vec::with_capacity(inputs.key.len());
        for (symbol, input) in inputs.key {
            key.push((symbol, self.input(input).await?));
        }
        for symbol in rows.iter().flat_map(|row| row.chars()) {
            self.check(
                symbol == ' ' || key.iter().any(|(of, _)| *of == symbol),
                || format!("the pattern has '{symbol}', which stands for nothing"),
            );
        }
        Ok((pattern.unwrap_or_default(), key))
    }

    async fn cooking(
        &mut self,
        recipe_id: String,
        cooking: CookingInput,
        properties: Properties,
        output: &ItemStack,
    ) -> wasmtime::Result<DynamicRecipe> {
        let CookingInput {
            station,
            input,
            experience,
            time,
        } = cooking;
        self.check(station != CookingType::Campfire || input.count == 1, || {
            "a campfire takes only one item".to_owned()
        });
        self.check((1..=MAX_COOKING_TIME).contains(&time), || {
            format!("cooking takes 1 to {MAX_COOKING_TIME} ticks, not {time}")
        });
        self.check(experience.is_finite() && experience >= 0.0, || {
            format!("{experience} is no amount of experience")
        });
        let recipe = OwnedCookingRecipe {
            recipe_id,
            category: properties.category,
            group: properties.group,
            show_notification: properties.show_notification,
            ingredient: self.input(input).await?,
            cooking_time: time as i32,
            experience,
            result: to_owned_result(output),
        };
        Ok(to_cooking_recipe(station, recipe))
    }

    async fn brewing(
        &mut self,
        recipe_id: String,
        inputs: BrewingInputs,
        output: ItemStack,
    ) -> wasmtime::Result<DynamicRecipe> {
        self.check(inputs.bottle.count == 1, || {
            "a brewing stand takes one item from each bottle slot".to_owned()
        });
        self.check(output.item_count <= 1, || {
            "a bottle slot has room for one item".to_owned()
        });
        for potion in inputs.potions.iter().flatten() {
            let name = potion.strip_prefix("minecraft:").unwrap_or(potion);
            self.check(Potion::from_name(name).is_some(), || {
                format!("there is no potion \"{potion}\"")
            });
        }
        Ok(DynamicRecipe::Brewing(OwnedBrewingRecipe {
            recipe_id,
            input: self.input(inputs.bottle).await?,
            input_potions: inputs.potions,
            reagent: self.input(inputs.reagent).await?,
            output,
        }))
    }

    /// The input, or why it cannot work.
    pub async fn read_input(
        mut self,
        input: RecipeInput,
    ) -> wasmtime::Result<Result<OwnedRecipeIngredient, String>> {
        let input = self.input(input).await?;
        Ok(self.error.map_or(Ok(input), Err))
    }

    /// The recipe, or why it cannot work.
    pub async fn read(
        mut self,
        recipe_id: String,
        recipe: Recipe,
    ) -> wasmtime::Result<Result<DynamicRecipe, String>> {
        let has_output = !matches!(
            recipe.kind,
            RecipeKind::SmithingTrim(_) | RecipeKind::Special
        );
        let output = self.output(recipe.output, has_output).await?;
        let properties = Properties {
            category: to_data_category(recipe.category),
            group: recipe.group,
            show_notification: recipe.show_notification,
        };
        let recipe = match recipe.kind {
            RecipeKind::Shaped(inputs) => {
                let (pattern, key) = self.shaped(inputs).await?;
                DynamicRecipe::Crafting(OwnedCraftingRecipe::Shaped {
                    recipe_id: Some(recipe_id),
                    category: properties.category,
                    group: properties.group,
                    show_notification: properties.show_notification,
                    key,
                    pattern,
                    result: to_owned_result(&output),
                })
            }
            RecipeKind::Shapeless(inputs) => {
                let count = inputs.len();
                self.check((1..=MAX_SHAPELESS_INGREDIENTS).contains(&count), || {
                    format!("a recipe has 1 to {MAX_SHAPELESS_INGREDIENTS} inputs, not {count}")
                });
                let mut ingredients = Vec::with_capacity(count);
                for input in inputs {
                    ingredients.push(self.input(input).await?);
                }
                DynamicRecipe::Crafting(OwnedCraftingRecipe::Shapeless {
                    recipe_id: Some(recipe_id),
                    category: properties.category,
                    group: properties.group,
                    show_notification: properties.show_notification,
                    ingredients,
                    result: to_owned_result(&output),
                })
            }
            RecipeKind::Cooking(cooking) => {
                self.cooking(recipe_id, cooking, properties, &output)
                    .await?
            }
            RecipeKind::Stonecutting(input) => {
                DynamicRecipe::Stonecutting(OwnedStonecutterRecipe {
                    recipe_id,
                    group: properties.group,
                    ingredient: self.input(input).await?,
                    result: to_owned_result(&output),
                })
            }
            RecipeKind::SmithingTransform(inputs) => {
                DynamicRecipe::SmithingTransform(OwnedSmithingTransformRecipe {
                    recipe_id,
                    template: self.optional_input(inputs.template).await?,
                    base: self.input(inputs.base).await?,
                    addition: self.optional_input(inputs.addition).await?,
                    result: output,
                })
            }
            RecipeKind::SmithingTrim(inputs) => {
                let pattern = TrimPattern::from_name(&inputs.pattern);
                self.check(pattern.is_some(), || {
                    format!("there is no armor trim pattern \"{}\"", inputs.pattern)
                });
                DynamicRecipe::SmithingTrim(OwnedSmithingTrimRecipe {
                    recipe_id,
                    template: self.input(inputs.template).await?,
                    base: self.input(inputs.base).await?,
                    addition: self.input(inputs.addition).await?,
                    pattern: pattern.unwrap_or(TrimPattern::Bolt),
                })
            }
            RecipeKind::Brewing(inputs) => self.brewing(recipe_id, inputs, output).await?,
            RecipeKind::Special => {
                return Ok(Err(
                    "the server has rules of its own for such a recipe".to_owned()
                ));
            }
        };
        Ok(self.error.map_or(Ok(recipe), Err))
    }
}

/// What a recipe has besides its items.
struct Properties {
    category: RecipeCategoryTypes,
    group: Option<String>,
    show_notification: bool,
}

impl Default for Properties {
    fn default() -> Self {
        Self {
            category: RecipeCategoryTypes::Misc,
            group: None,
            show_notification: true,
        }
    }
}

impl PluginHostState {
    fn recipe_stack(&mut self, stack: ItemStack) -> wasmtime::Result<Resource<ItemStackHandle>> {
        self.add(Arc::new(Mutex::new(stack)))
    }

    fn recipe_input(&mut self, ingredient: OwnedRecipeIngredient) -> wasmtime::Result<RecipeInput> {
        let items = match ingredient {
            OwnedRecipeIngredient::Simple(id) => Ingredient::Item(id),
            OwnedRecipeIngredient::Tagged(tag) => Ingredient::Tag(tag),
            OwnedRecipeIngredient::OneOf(ids) => Ingredient::OneOf(ids),
            OwnedRecipeIngredient::Stack(stack) => {
                let components = match stack.components {
                    None => None,
                    Some(IngredientComponents::Of(stack)) => {
                        Some(NeededComponents::AtLeast(self.recipe_stack(stack)?))
                    }
                    Some(IngredientComponents::Exact(stacks)) => {
                        let stacks = stacks.into_iter().map(|stack| self.recipe_stack(stack));
                        Some(NeededComponents::Exactly(stacks.collect::<Result<_, _>>()?))
                    }
                };
                return Ok(RecipeInput {
                    count: stack.count,
                    components,
                    ..self.recipe_input(stack.items)?
                });
            }
        };
        Ok(RecipeInput {
            items,
            count: 1,
            components: None,
        })
    }

    fn cooking_recipe(
        &mut self,
        recipe: OwnedCookingRecipeType,
    ) -> wasmtime::Result<(CookingInput, Properties, OwnedRecipeResult)> {
        let (station, recipe) = match recipe {
            OwnedCookingRecipeType::Smelting(recipe) => (CookingType::Smelting, recipe),
            OwnedCookingRecipeType::Blasting(recipe) => (CookingType::Blasting, recipe),
            OwnedCookingRecipeType::Smoking(recipe) => (CookingType::Smoking, recipe),
            OwnedCookingRecipeType::CampfireCooking(recipe) => (CookingType::Campfire, recipe),
        };
        let cooking = CookingInput {
            station,
            input: self.recipe_input(recipe.ingredient)?,
            experience: recipe.experience,
            time: recipe.cooking_time.max(0) as u32,
        };
        let properties = Properties {
            category: recipe.category,
            group: recipe.group,
            show_notification: recipe.show_notification,
        };
        Ok((cooking, properties, recipe.result))
    }

    pub(super) fn recipe(&mut self, recipe: DynamicRecipe) -> wasmtime::Result<Recipe> {
        let stack_of =
            |result: &OwnedRecipeResult| RecipeResult::from_owned(result).to_item_stack();
        let mut properties = Properties::default();
        let (kind, output) = match recipe {
            DynamicRecipe::Crafting(OwnedCraftingRecipe::Shaped {
                category,
                group,
                show_notification,
                key,
                pattern,
                result,
                ..
            }) => {
                properties = Properties {
                    category,
                    group,
                    show_notification,
                };
                let key = key
                    .into_iter()
                    .map(|(symbol, of)| Ok((symbol, self.recipe_input(of)?)))
                    .collect::<wasmtime::Result<_>>()?;
                let inputs = ShapedInputs { pattern, key };
                (RecipeKind::Shaped(inputs), Some(stack_of(&result)))
            }
            DynamicRecipe::Crafting(OwnedCraftingRecipe::Shapeless {
                category,
                group,
                show_notification,
                ingredients,
                result,
                ..
            }) => {
                properties = Properties {
                    category,
                    group,
                    show_notification,
                };
                let inputs = ingredients.into_iter().map(|of| self.recipe_input(of));
                let inputs = inputs.collect::<Result<_, _>>()?;
                (RecipeKind::Shapeless(inputs), Some(stack_of(&result)))
            }
            DynamicRecipe::Cooking(recipe) => {
                let (cooking, of_recipe, result) = self.cooking_recipe(recipe)?;
                properties = of_recipe;
                (RecipeKind::Cooking(cooking), Some(stack_of(&result)))
            }
            DynamicRecipe::Stonecutting(recipe) => {
                properties.group = recipe.group;
                let input = self.recipe_input(recipe.ingredient)?;
                (
                    RecipeKind::Stonecutting(input),
                    Some(stack_of(&recipe.result)),
                )
            }
            DynamicRecipe::SmithingTransform(recipe) => {
                let template = recipe.template.map(|of| self.recipe_input(of));
                let addition = recipe.addition.map(|of| self.recipe_input(of));
                let inputs = SmithingInputs {
                    template: template.transpose()?,
                    base: self.recipe_input(recipe.base)?,
                    addition: addition.transpose()?,
                };
                (RecipeKind::SmithingTransform(inputs), Some(recipe.result))
            }
            DynamicRecipe::SmithingTrim(recipe) => {
                let inputs = SmithingTrimInputs {
                    template: self.recipe_input(recipe.template)?,
                    base: self.recipe_input(recipe.base)?,
                    addition: self.recipe_input(recipe.addition)?,
                    pattern: recipe.pattern.asset_id().to_owned(),
                };
                (RecipeKind::SmithingTrim(inputs), None)
            }
            DynamicRecipe::Brewing(recipe) => {
                let inputs = BrewingInputs {
                    bottle: self.recipe_input(recipe.input)?,
                    potions: recipe.input_potions,
                    reagent: self.recipe_input(recipe.reagent)?,
                };
                (RecipeKind::Brewing(inputs), Some(recipe.output))
            }
            DynamicRecipe::SpecialCrafting(recipe) => {
                properties.category = recipe.category;
                (RecipeKind::Special, None)
            }
        };
        let output = output.filter(|output| !output.is_empty());
        Ok(Recipe {
            kind,
            output: output.map(|output| self.recipe_stack(output)).transpose()?,
            group: properties.group,
            category: to_wit_category(&properties.category),
            show_notification: properties.show_notification,
        })
    }
}
