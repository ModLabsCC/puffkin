use std::collections::HashSet;

use puffkin_data::recipes::{RecipeCategoryTypes, RecipeIngredientTypes, RecipeResultStruct};

use puffkin_data::tag::Taggable;
use puffkin_data::{item::Item, item_stack::ItemStack};

#[derive(Clone, Debug)]
pub enum OwnedRecipeIngredient {
    Simple(String),
    Tagged(String),
    OneOf(Vec<String>),
    /// Only from plugins.
    Stack(Box<StackIngredient>),
}

/// More than one item, or only those with certain data components.
#[derive(Clone)]
pub struct StackIngredient {
    pub items: OwnedRecipeIngredient,
    pub count: u8,
    pub components: Option<IngredientComponents>,
}

#[derive(Clone)]
pub enum IngredientComponents {
    /// At least those that are set or removed on this stack.
    Of(ItemStack),
    /// Exactly those of one of these stacks, which also has to be the same item.
    Exact(Vec<ItemStack>),
}

impl From<&RecipeIngredientTypes> for OwnedRecipeIngredient {
    fn from(ingredient: &RecipeIngredientTypes) -> Self {
        match ingredient {
            RecipeIngredientTypes::Simple(id) => Self::Simple((*id).to_owned()),
            RecipeIngredientTypes::Tagged(tag) => Self::Tagged((*tag).to_owned()),
            RecipeIngredientTypes::OneOf(ids) => {
                Self::OneOf(ids.iter().map(|id| (*id).to_owned()).collect())
            }
        }
    }
}

impl std::fmt::Debug for StackIngredient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StackIngredient")
            .field("items", &self.items)
            .field("count", &self.count)
            .field("has_components", &self.components.is_some())
            .finish()
    }
}

impl OwnedRecipeIngredient {
    /// Whether `stack` has everything that the recipe takes from it.
    #[must_use]
    pub fn matches(&self, stack: &ItemStack) -> bool {
        self.matches_except_count(stack) && stack.item_count >= self.count()
    }

    #[must_use]
    pub fn matches_except_count(&self, stack: &ItemStack) -> bool {
        if stack.is_empty() || !self.match_item(stack.item) {
            return false;
        }
        let Self::Stack(ingredient) = self else {
            return true;
        };
        match &ingredient.components {
            None => true,
            Some(IngredientComponents::Of(components)) => stack.has_components_of(components),
            Some(IngredientComponents::Exact(stacks)) => stacks
                .iter()
                .any(|wanted| wanted.are_items_and_components_equal(stack)),
        }
    }

    /// How many items the recipe takes.
    #[must_use]
    pub const fn count(&self) -> u8 {
        match self {
            Self::Stack(ingredient) => ingredient.count,
            _ => 1,
        }
    }

    /// The items without what else they need.
    #[must_use]
    pub fn items(&self) -> &Self {
        match self {
            Self::Stack(ingredient) => ingredient.items.items(),
            _ => self,
        }
    }

    /// Whether the item is right. The recipe can ask for more.
    #[must_use]
    pub fn match_item(&self, item: &Item) -> bool {
        match self {
            Self::Stack(ingredient) => ingredient.items.match_item(item),
            Self::Simple(id) => id.strip_prefix("minecraft:").unwrap_or(id) == item.registry_key,
            Self::Tagged(tag) => item.is_tagged_with(tag).unwrap_or(false),
            Self::OneOf(ids) => ids
                .iter()
                .any(|id| id.strip_prefix("minecraft:").unwrap_or(id) == item.registry_key),
        }
    }
}

#[derive(Clone)]
pub struct OwnedRecipeResult {
    pub item_id: String,
    pub count: u8,
    /// The whole result, for recipes that set data components on it.
    pub stack: Option<ItemStack>,
}

impl From<&RecipeResultStruct> for OwnedRecipeResult {
    fn from(result: &RecipeResultStruct) -> Self {
        Self {
            item_id: result.id.to_owned(),
            count: result.count,
            stack: Some(result.into()),
        }
    }
}

impl std::fmt::Debug for OwnedRecipeResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OwnedRecipeResult")
            .field("item_id", &self.item_id)
            .field("count", &self.count)
            .field("has_stack", &self.stack.is_some())
            .finish()
    }
}

#[derive(Clone, Debug)]
pub enum OwnedCraftingRecipe {
    Shaped {
        recipe_id: Option<String>,
        category: RecipeCategoryTypes,
        group: Option<String>,
        show_notification: bool,
        key: Vec<(char, OwnedRecipeIngredient)>,
        pattern: Vec<String>,
        result: OwnedRecipeResult,
    },
    Shapeless {
        recipe_id: Option<String>,
        category: RecipeCategoryTypes,
        group: Option<String>,
        show_notification: bool,
        ingredients: Vec<OwnedRecipeIngredient>,
        result: OwnedRecipeResult,
    },
}

#[derive(Clone, Debug)]
pub struct OwnedCookingRecipe {
    pub recipe_id: String,
    pub category: RecipeCategoryTypes,
    pub group: Option<String>,
    pub show_notification: bool,
    pub ingredient: OwnedRecipeIngredient,
    pub cooking_time: i32,
    pub experience: f32,
    pub result: OwnedRecipeResult,
}

#[derive(Clone, Debug)]
pub enum OwnedCookingRecipeType {
    Blasting(OwnedCookingRecipe),
    Smelting(OwnedCookingRecipe),
    Smoking(OwnedCookingRecipe),
    CampfireCooking(OwnedCookingRecipe),
}

#[derive(Clone)]
pub struct OwnedBrewingRecipe {
    pub recipe_id: String,
    pub input: OwnedRecipeIngredient,
    /// The input has to be one of these potions. None if it can be any or no potion.
    pub input_potions: Option<Vec<String>>,
    pub reagent: OwnedRecipeIngredient,
    pub output: ItemStack,
}

impl std::fmt::Debug for OwnedBrewingRecipe {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OwnedBrewingRecipe")
            .field("recipe_id", &self.recipe_id)
            .field("input", &self.input)
            .field("input_potions", &self.input_potions)
            .field("reagent", &self.reagent)
            .field("output_item", &self.output.item.registry_key)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug)]
pub struct OwnedStonecutterRecipe {
    pub recipe_id: String,
    pub group: Option<String>,
    pub ingredient: OwnedRecipeIngredient,
    pub result: OwnedRecipeResult,
}

#[derive(Clone)]
pub struct OwnedSmithingTransformRecipe {
    pub recipe_id: String,
    pub template: Option<OwnedRecipeIngredient>,
    pub base: OwnedRecipeIngredient,
    pub addition: Option<OwnedRecipeIngredient>,
    pub result: ItemStack,
}

impl std::fmt::Debug for OwnedSmithingTransformRecipe {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OwnedSmithingTransformRecipe")
            .field("recipe_id", &self.recipe_id)
            .field("template", &self.template)
            .field("base", &self.base)
            .field("addition", &self.addition)
            .field("result_item", &self.result.item.registry_key)
            .field("result_count", &self.result.item_count)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug)]
pub struct OwnedSmithingTrimRecipe {
    pub recipe_id: String,
    pub template: OwnedRecipeIngredient,
    pub base: OwnedRecipeIngredient,
    pub addition: OwnedRecipeIngredient,
    pub pattern: puffkin_data::trim_pattern::TrimPattern,
}

#[derive(Clone, Debug)]
pub struct OwnedSpecialCraftingRecipe {
    pub recipe_id: String,
    pub category: RecipeCategoryTypes,
}

#[derive(Clone, Debug)]
pub enum DynamicRecipe {
    Crafting(OwnedCraftingRecipe),
    Cooking(OwnedCookingRecipeType),
    Brewing(OwnedBrewingRecipe),
    Stonecutting(OwnedStonecutterRecipe),
    SmithingTransform(OwnedSmithingTransformRecipe),
    SmithingTrim(OwnedSmithingTrimRecipe),
    SpecialCrafting(OwnedSpecialCraftingRecipe),
}

impl DynamicRecipe {
    /// Whether it asks for more than an item. Such a recipe comes before those of the game,
    /// because it is for something that only looks like their ingredients.
    #[must_use]
    pub fn is_specific(&self) -> bool {
        let is_specific = |ingredient: &_| matches!(ingredient, OwnedRecipeIngredient::Stack(_));
        match self {
            Self::Crafting(OwnedCraftingRecipe::Shaped { key, .. }) => {
                key.iter().any(|(_, ingredient)| is_specific(ingredient))
            }
            Self::Crafting(OwnedCraftingRecipe::Shapeless { ingredients, .. }) => {
                ingredients.iter().any(is_specific)
            }
            Self::Cooking(
                OwnedCookingRecipeType::Blasting(r)
                | OwnedCookingRecipeType::Smelting(r)
                | OwnedCookingRecipeType::Smoking(r)
                | OwnedCookingRecipeType::CampfireCooking(r),
            ) => is_specific(&r.ingredient),
            Self::Brewing(r) => is_specific(&r.input) || is_specific(&r.reagent),
            Self::Stonecutting(r) => is_specific(&r.ingredient),
            Self::SmithingTransform(r) => [r.template.as_ref(), Some(&r.base), r.addition.as_ref()]
                .into_iter()
                .flatten()
                .any(is_specific),
            Self::SmithingTrim(r) => [&r.template, &r.base, &r.addition]
                .into_iter()
                .any(is_specific),
            Self::SpecialCrafting(_) => false,
        }
    }

    #[must_use]
    pub fn recipe_id(&self) -> Option<&str> {
        match self {
            Self::Crafting(
                OwnedCraftingRecipe::Shaped { recipe_id, .. }
                | OwnedCraftingRecipe::Shapeless { recipe_id, .. },
            ) => recipe_id.as_deref(),
            Self::Cooking(
                OwnedCookingRecipeType::Blasting(r)
                | OwnedCookingRecipeType::Smelting(r)
                | OwnedCookingRecipeType::Smoking(r)
                | OwnedCookingRecipeType::CampfireCooking(r),
            ) => Some(&r.recipe_id),
            Self::Brewing(r) => Some(&r.recipe_id),
            Self::Stonecutting(r) => Some(&r.recipe_id),
            Self::SmithingTransform(r) => Some(&r.recipe_id),
            Self::SmithingTrim(r) => Some(&r.recipe_id),
            Self::SpecialCrafting(r) => Some(&r.recipe_id),
        }
    }
}

/// The recipes of a server: those of the game, without the `removed` ones, and the `added` ones.
#[derive(Clone, Debug, Default)]
pub struct Recipes {
    /// From data packs and plugins.
    pub added: Vec<DynamicRecipe>,
    /// The ids of the game's own recipes that this server lacks. One with the same id can be in
    /// `added` instead.
    pub removed: HashSet<String>,
}

impl Recipes {
    /// Whether this server has the game's own recipe of that id.
    #[must_use]
    pub fn has_built_in(&self, id: &str) -> bool {
        !self.removed.contains(id)
    }

    /// The first recipe that fits, in the order in which the server tries them.
    pub fn find<T>(
        &self,
        built_in: impl FnOnce() -> Option<T>,
        added: impl Fn(&DynamicRecipe) -> Option<T>,
    ) -> Option<T> {
        let find_added = |is_specific| {
            self.added
                .iter()
                .filter(|recipe| recipe.is_specific() == is_specific)
                .find_map(&added)
        };
        find_added(true)
            .or_else(built_in)
            .or_else(|| find_added(false))
    }
}
