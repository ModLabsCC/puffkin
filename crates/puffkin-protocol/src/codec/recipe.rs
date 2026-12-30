use std::collections::HashSet;

use puffkin_data::recipes::RecipeCategoryTypes;

use puffkin_data::tag::Taggable;
use puffkin_data::{item::Item, item_stack::ItemStack};

#[derive(Clone, Debug)]
pub enum OwnedRecipeIngredient {
    Simple(String),
    Tagged(String),
    OneOf(Vec<String>),
}

impl OwnedRecipeIngredient {
    #[must_use]
    pub fn match_item(&self, item: &Item) -> bool {
        match self {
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

#[derive(Clone, Debug)]
pub struct OwnedBrewingRecipe {
    pub recipe_id: String,
    pub input_item: String,
    pub input_potion: Option<String>,
    pub reagent: String,
    pub output_item: String,
    pub output_potion: Option<String>,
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
}
