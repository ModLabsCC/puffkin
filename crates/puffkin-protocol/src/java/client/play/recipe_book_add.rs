use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::packet::clientbound::play::RECIPE_BOOK_ADD;
use puffkin_data::recipes::{
    CookingRecipe, CookingRecipeType, CraftingRecipeTypes, RECIPES_COOKING, RECIPES_CRAFTING,
    RECIPES_STONECUTTING, RecipeCategoryTypes, RecipeIngredientTypes, RecipeResultStruct,
};
use puffkin_macros::java_packet;
use puffkin_util::version::JavaMinecraftVersion;
use std::{
    collections::{HashMap, HashSet},
    io::Write,
};

use crate::codec::item_stack_seralizer::ItemStackTemplateSerializer;
use crate::packet::MultiVersionJavaPacket;
use crate::{ClientPacket, VarInt, WritingError, ser::NetworkWriteExt};

// Recipe Display type IDs
const RECIPE_DISPLAY_SHAPELESS: i32 = 0;
const RECIPE_DISPLAY_SHAPED: i32 = 1;
const RECIPE_DISPLAY_FURNACE: i32 = 2;

// Slot Display base type IDs (26.2)
const SLOT_DISPLAY_EMPTY: u32 = 0;
const SLOT_DISPLAY_ANY_FUEL: u32 = 1;
const SLOT_DISPLAY_ITEM: u32 = 4;
const SLOT_DISPLAY_ITEM_STACK: u32 = 5;
const SLOT_DISPLAY_COMPOSITE: u32 = 10;

const ENTRY_FLAG_NOTIFICATION: u8 = 0x01;
const ENTRY_FLAG_HIGHLIGHT: u8 = 0x02;

// RecipeBookCategory IDs
const CATEGORY_CRAFTING_BUILDING: i32 = 0;
const CATEGORY_CRAFTING_REDSTONE: i32 = 1;
const CATEGORY_CRAFTING_EQUIPMENT: i32 = 2;
const CATEGORY_CRAFTING_MISC: i32 = 3;
const CATEGORY_FURNACE_FOOD: i32 = 4;
const CATEGORY_FURNACE_BLOCKS: i32 = 5;
const CATEGORY_FURNACE_MISC: i32 = 6;
const CATEGORY_BLAST_FURNACE_BLOCKS: i32 = 7;
const CATEGORY_BLAST_FURNACE_MISC: i32 = 8;
const CATEGORY_SMOKER_FOOD: i32 = 9;
const CATEGORY_CAMPFIRE: i32 = 12;

use crate::codec::recipe::{
    DynamicRecipe, IngredientComponents, OwnedCookingRecipe, OwnedCookingRecipeType,
    OwnedCraftingRecipe, OwnedRecipeIngredient, Recipes, StackIngredient,
};

/// A recipe that the recipe book shows.
pub enum DisplayedRecipe<'a> {
    Crafting(&'static CraftingRecipeTypes),
    Cooking(&'static CookingRecipeType),
    AddedCrafting(&'a OwnedCraftingRecipe),
    AddedCooking(&'a OwnedCookingRecipeType),
}

impl<'a> DisplayedRecipe<'a> {
    fn group(&self) -> Option<&'a str> {
        match self {
            Self::Crafting(recipe) => match recipe {
                CraftingRecipeTypes::CraftingShaped { group, .. }
                | CraftingRecipeTypes::CraftingShapeless { group, .. }
                | CraftingRecipeTypes::CraftingTransmute { group, .. } => *group,
                CraftingRecipeTypes::CraftingDecoratedPot { .. }
                | CraftingRecipeTypes::CraftingSpecial { .. } => None,
            },
            Self::Cooking(
                CookingRecipeType::Smelting(recipe)
                | CookingRecipeType::Blasting(recipe)
                | CookingRecipeType::Smoking(recipe)
                | CookingRecipeType::CampfireCooking(recipe),
            ) => recipe.group,
            Self::AddedCrafting(
                OwnedCraftingRecipe::Shaped { group, .. }
                | OwnedCraftingRecipe::Shapeless { group, .. },
            ) => group.as_deref(),
            Self::AddedCooking(
                OwnedCookingRecipeType::Smelting(recipe)
                | OwnedCookingRecipeType::Blasting(recipe)
                | OwnedCookingRecipeType::Smoking(recipe)
                | OwnedCookingRecipeType::CampfireCooking(recipe),
            ) => recipe.group.as_deref(),
        }
    }
    const fn book_category(&self) -> i32 {
        match self {
            Self::Crafting(
                CraftingRecipeTypes::CraftingShaped { category, .. }
                | CraftingRecipeTypes::CraftingShapeless { category, .. }
                | CraftingRecipeTypes::CraftingTransmute { category, .. },
            )
            | Self::AddedCrafting(
                OwnedCraftingRecipe::Shaped { category, .. }
                | OwnedCraftingRecipe::Shapeless { category, .. },
            ) => crafting_category(category),
            Self::Crafting(
                CraftingRecipeTypes::CraftingDecoratedPot { .. }
                | CraftingRecipeTypes::CraftingSpecial { .. },
            ) => CATEGORY_CRAFTING_MISC,
            Self::Cooking(CookingRecipeType::Smelting(CookingRecipe { category, .. }))
            | Self::AddedCooking(OwnedCookingRecipeType::Smelting(OwnedCookingRecipe {
                category,
                ..
            })) => match category {
                RecipeCategoryTypes::Food => CATEGORY_FURNACE_FOOD,
                RecipeCategoryTypes::Blocks => CATEGORY_FURNACE_BLOCKS,
                _ => CATEGORY_FURNACE_MISC,
            },
            Self::Cooking(CookingRecipeType::Blasting(CookingRecipe { category, .. }))
            | Self::AddedCooking(OwnedCookingRecipeType::Blasting(OwnedCookingRecipe {
                category,
                ..
            })) => match category {
                RecipeCategoryTypes::Blocks => CATEGORY_BLAST_FURNACE_BLOCKS,
                _ => CATEGORY_BLAST_FURNACE_MISC,
            },
            Self::Cooking(CookingRecipeType::Smoking(_))
            | Self::AddedCooking(OwnedCookingRecipeType::Smoking(_)) => CATEGORY_SMOKER_FOOD,
            Self::Cooking(CookingRecipeType::CampfireCooking(_))
            | Self::AddedCooking(OwnedCookingRecipeType::CampfireCooking(_)) => CATEGORY_CAMPFIRE,
        }
    }

    const fn show_notification(&self) -> bool {
        match self {
            Self::Crafting(CraftingRecipeTypes::CraftingShaped {
                show_notification, ..
            })
            | Self::AddedCrafting(
                OwnedCraftingRecipe::Shaped {
                    show_notification, ..
                }
                | OwnedCraftingRecipe::Shapeless {
                    show_notification, ..
                },
            )
            | Self::AddedCooking(
                OwnedCookingRecipeType::Smelting(OwnedCookingRecipe {
                    show_notification, ..
                })
                | OwnedCookingRecipeType::Blasting(OwnedCookingRecipe {
                    show_notification, ..
                })
                | OwnedCookingRecipeType::Smoking(OwnedCookingRecipe {
                    show_notification, ..
                })
                | OwnedCookingRecipeType::CampfireCooking(OwnedCookingRecipe {
                    show_notification,
                    ..
                }),
            ) => *show_notification,
            Self::Crafting(_) | Self::Cooking(_) => true,
        }
    }
}

/// The recipes of the recipe book, the added ones after the built-in ones, with their numbers.
///
/// Clients name a recipe by its number. Removed recipes keep theirs, so the others don't change.
pub fn displayed_recipes(recipes: &Recipes) -> impl Iterator<Item = (i32, DisplayedRecipe<'_>)> {
    displayed(&recipes.added, &recipes.removed)
}

fn displayed<'a>(
    added: &'a [DynamicRecipe],
    removed: &HashSet<String>,
) -> impl Iterator<Item = (i32, DisplayedRecipe<'a>)> {
    let added = added.iter().filter_map(|recipe| match recipe {
        DynamicRecipe::Crafting(recipe) => Some(DisplayedRecipe::AddedCrafting(recipe)),
        DynamicRecipe::Cooking(recipe) => Some(DisplayedRecipe::AddedCooking(recipe)),
        DynamicRecipe::Brewing(_)
        | DynamicRecipe::Stonecutting(_)
        | DynamicRecipe::SmithingTransform(_)
        | DynamicRecipe::SmithingTrim(_)
        | DynamicRecipe::SpecialCrafting(_) => None,
    });
    (0..)
        .zip(displayed_built_in().chain(added))
        .filter(|(_, recipe)| match recipe {
            DisplayedRecipe::Crafting(recipe) => !removed.contains(recipe.recipe_id()),
            DisplayedRecipe::Cooking(recipe) => !removed.contains(recipe.recipe().recipe_id),
            DisplayedRecipe::AddedCrafting(_) | DisplayedRecipe::AddedCooking(_) => true,
        })
}

fn displayed_built_in<'a>() -> impl Iterator<Item = DisplayedRecipe<'a>> {
    let crafting = RECIPES_CRAFTING.iter().filter(|recipe| {
        !matches!(
            recipe,
            CraftingRecipeTypes::CraftingSpecial { .. }
                | CraftingRecipeTypes::CraftingDecoratedPot { .. }
        )
    });
    crafting
        .map(DisplayedRecipe::Crafting)
        .chain(RECIPES_COOKING.iter().map(DisplayedRecipe::Cooking))
}

/// The numbers that [`displayed_recipes`] gives those of the `added` recipes that `is_wanted`.
pub fn added_display_ids(
    added: &[DynamicRecipe],
    is_wanted: impl Fn(&DynamicRecipe) -> bool,
) -> Vec<VarInt> {
    let displayed = added.iter().filter(|recipe| {
        matches!(
            recipe,
            DynamicRecipe::Crafting(_) | DynamicRecipe::Cooking(_)
        )
    });
    (displayed_built_in().count()..)
        .zip(displayed)
        .filter(|(_, recipe)| is_wanted(recipe))
        .map(|(id, _)| VarInt(id as i32))
        .collect()
}

/// Clientbound packet that adds recipes to the client's recipe book.
/// `replace = true` means the client replaces its current recipe list.
#[java_packet(RECIPE_BOOK_ADD)]
pub struct CRecipeBookAdd<'a> {
    pub replace: bool,
    pub dynamic_recipes: &'a [DynamicRecipe],
}

impl<'a> CRecipeBookAdd<'a> {
    #[must_use]
    pub const fn new(replace: bool, dynamic_recipes: &'a [DynamicRecipe]) -> Self {
        Self {
            replace,
            dynamic_recipes,
        }
    }
}

/// Like [`CRecipeBookAdd`] for the recipes of this server, all or some of them.
pub struct CRecipeBookGive<'a> {
    replace: bool,
    recipes: &'a Recipes,
    display_ids: Option<&'a [VarInt]>,
}

impl<'a> CRecipeBookGive<'a> {
    /// Adds the recipes with the `display_ids`, as new ones.
    #[must_use]
    pub const fn new(recipes: &'a Recipes, display_ids: &'a [VarInt]) -> Self {
        Self {
            replace: false,
            recipes,
            display_ids: Some(display_ids),
        }
    }

    /// Adds all recipes, or replaces those that the client has.
    #[must_use]
    pub const fn all(recipes: &'a Recipes, replace: bool) -> Self {
        Self {
            replace,
            recipes,
            display_ids: None,
        }
    }
}

impl MultiVersionJavaPacket for CRecipeBookGive<'_> {
    fn to_id(version: JavaMinecraftVersion) -> i32 {
        RECIPE_BOOK_ADD.to_id(version)
    }
}

fn write_item_slot_display(
    write: &mut impl Write,
    item: &Item,
    version: JavaMinecraftVersion,
) -> Result<(), WritingError> {
    if item.custom.is_some() {
        return write_item_stack_slot_display(write, item, 1, version);
    }
    write.write_var_int(&VarInt(SLOT_DISPLAY_ITEM as i32))?;
    write.write_var_int(&VarInt(item.id as i32))?;
    Ok(())
}

fn write_item_stack_slot_display(
    write: &mut impl Write,
    item: &Item,
    count: u8,
    version: JavaMinecraftVersion,
) -> Result<(), WritingError> {
    let static_item = Item::from_id(item.id)
        .ok_or_else(|| WritingError::Message(format!("item id {} must exist", item.id)))?;
    write_stack_slot_display(write, ItemStack::new(count, static_item), version)
}

fn write_stack_slot_display(
    write: &mut impl Write,
    stack: ItemStack,
    version: JavaMinecraftVersion,
) -> Result<(), WritingError> {
    // A result without an `id` lowers to air, which vanilla rejects as an item stack
    if stack.is_empty() {
        return write_empty_slot_display(write, version);
    }
    write.write_var_int(&VarInt(SLOT_DISPLAY_ITEM_STACK as i32))?;
    ItemStackTemplateSerializer::from(stack).write_with_version(write, &version)
}

fn write_empty_slot_display(
    write: &mut impl Write,
    _version: JavaMinecraftVersion,
) -> Result<(), WritingError> {
    write.write_var_int(&VarInt(SLOT_DISPLAY_EMPTY as i32))?;
    Ok(())
}

fn write_any_fuel_slot_display(
    write: &mut impl Write,
    _version: JavaMinecraftVersion,
) -> Result<(), WritingError> {
    write.write_var_int(&VarInt(SLOT_DISPLAY_ANY_FUEL as i32))?;
    Ok(())
}

fn resolve_item_tag(tag: &str) -> Option<Vec<&'static Item>> {
    let item_names = puffkin_data::tag::get_tag_values(puffkin_data::tag::RegistryKey::Item, tag)?;

    let mut items = Vec::new();
    for name in item_names.iter() {
        let key = name.strip_prefix("minecraft:").unwrap_or(name);
        if let Some(item) = Item::from_registry_key(key) {
            items.push(item);
        }
    }
    if items.is_empty() { None } else { Some(items) }
}

fn write_ingredient_slot_display(
    write: &mut impl Write,
    ingredient: &RecipeIngredientTypes,
    version: JavaMinecraftVersion,
) -> Result<(), WritingError> {
    match ingredient {
        RecipeIngredientTypes::Simple(id) => {
            let key = id.strip_prefix("minecraft:").unwrap_or(id);
            if let Some(item) = Item::from_registry_key(key) {
                write_item_slot_display(write, item, version)?;
            } else {
                write_empty_slot_display(write, version)?;
            }
        }
        RecipeIngredientTypes::Tagged(tag) => {
            if let Some(items) = resolve_item_tag(tag) {
                if items.len() == 1 {
                    write_item_slot_display(write, items[0], version)?;
                } else {
                    write.write_var_int(&VarInt(SLOT_DISPLAY_COMPOSITE as i32))?;
                    write.write_var_int(&VarInt(items.len() as i32))?;
                    for item in &items {
                        write_item_slot_display(write, item, version)?;
                    }
                }
            } else {
                write_empty_slot_display(write, version)?;
            }
        }
        RecipeIngredientTypes::OneOf(ids) => {
            let mut items: Vec<&Item> = Vec::new();
            for id in *ids {
                let key = id.strip_prefix("minecraft:").unwrap_or(id);
                if let Some(item) = Item::from_registry_key(key) {
                    items.push(item);
                }
            }
            if items.is_empty() {
                write_empty_slot_display(write, version)?;
            } else if items.len() == 1 {
                write_item_slot_display(write, items[0], version)?;
            } else {
                write.write_var_int(&VarInt(SLOT_DISPLAY_COMPOSITE as i32))?;
                write.write_var_int(&VarInt(items.len() as i32))?;
                for item in &items {
                    write_item_slot_display(write, item, version)?;
                }
            }
        }
    }
    Ok(())
}

/// Write a single Ingredient as a `HolderSet`<Item> for craftingRequirements.
///
/// Vanilla wire format for `ByteBufCodecs.holderSet(Registries.ITEM)`:
///   VarInt(0)     -> named tag reference (followed by `ResourceLocation`)
///   VarInt(n + 1) -> direct list of n item IDs
fn write_ingredient_holderset(
    write: &mut impl Write,
    ingredient: &RecipeIngredientTypes,
) -> Result<(), WritingError> {
    match ingredient {
        RecipeIngredientTypes::Simple(id) => {
            let key = id.strip_prefix("minecraft:").unwrap_or(id);
            // 1 item -> VarInt(1 + 1) = VarInt(2)
            write.write_var_int(&VarInt(2))?;
            if let Some(item) = Item::from_registry_key(key) {
                write.write_var_int(&VarInt(item.base().id as i32))?;
            } else {
                // Non-empty fallback item to prevent client UnsupportedOperationException
                write.write_var_int(&VarInt(0))?;
            }
        }
        RecipeIngredientTypes::Tagged(tag) => {
            if let Some(items) = resolve_item_tag(tag) {
                write.write_var_int(&VarInt(items.len() as i32 + 1))?;
                for item in &items {
                    write.write_var_int(&VarInt(item.base().id as i32))?;
                }
            } else {
                let tag = tag.strip_prefix('#').unwrap_or(tag);
                let full_tag = if tag.contains(':') {
                    tag.to_string()
                } else {
                    format!("minecraft:{tag}")
                };
                write.write_var_int(&VarInt(0))?;
                write.write_string(&full_tag)?;
            }
        }
        RecipeIngredientTypes::OneOf(ids) => {
            let items: Vec<i32> = ids
                .iter()
                .filter_map(|id| {
                    let key = id.strip_prefix("minecraft:").unwrap_or(id);
                    Item::from_registry_key(key).map(|item| item.base().id as i32)
                })
                .collect();
            if items.is_empty() {
                write.write_var_int(&VarInt(2))?;
                write.write_var_int(&VarInt(0))?;
            } else {
                write.write_var_int(&VarInt(items.len() as i32 + 1))?;
                for id in &items {
                    write.write_var_int(&VarInt(*id))?;
                }
            }
        }
    }
    Ok(())
}

fn write_result_slot_display(
    write: &mut impl Write,
    result: &RecipeResultStruct,
    version: JavaMinecraftVersion,
) -> Result<(), WritingError> {
    let key = result.id.strip_prefix("minecraft:").unwrap_or(result.id);
    if let Some(item) = Item::from_registry_key(key) {
        write_item_stack_slot_display(write, item, result.count, version)?;
    } else {
        write_empty_slot_display(write, version)?;
    }
    Ok(())
}

fn write_optional_var_int(write: &mut impl Write, value: Option<i32>) -> Result<(), WritingError> {
    let encoded = value.map_or(Ok(0), |v| {
        v.checked_add(1)
            .ok_or_else(|| WritingError::Message(format!("group id {v} overflow")))
    })?;
    write.write_var_int(&VarInt(encoded))?;
    Ok(())
}
const fn entry_flags(replace: bool, notification: bool, highlight: bool) -> u8 {
    if replace {
        return 0;
    }

    (if notification {
        ENTRY_FLAG_NOTIFICATION
    } else {
        0
    }) | (if highlight { ENTRY_FLAG_HIGHLIGHT } else { 0 })
}

const fn crafting_category(cat: &RecipeCategoryTypes) -> i32 {
    match cat {
        RecipeCategoryTypes::Equipment => CATEGORY_CRAFTING_EQUIPMENT,
        RecipeCategoryTypes::Building | RecipeCategoryTypes::Blocks => CATEGORY_CRAFTING_BUILDING,
        RecipeCategoryTypes::Restone => CATEGORY_CRAFTING_REDSTONE,
        RecipeCategoryTypes::Food | RecipeCategoryTypes::Misc => CATEGORY_CRAFTING_MISC,
    }
}

/// Vanilla `RecipeDisplay`: what the client shows of a recipe.
#[allow(clippy::too_many_lines)]
pub(super) fn write_recipe_display(
    write: &mut impl Write,
    recipe: &DisplayedRecipe<'_>,
    version: JavaMinecraftVersion,
) -> Result<(), WritingError> {
    match recipe {
        DisplayedRecipe::Crafting(recipe) => {
            let result = match recipe {
                CraftingRecipeTypes::CraftingShaped {
                    pattern,
                    key,
                    result,
                    ..
                } => {
                    let height = pattern.len() as i32;
                    let width = pattern.first().map_or(0, |r| r.len()) as i32;
                    write_shaped_display_start(write, width, height)?;
                    for ch in pattern.iter().flat_map(|row| row.chars()) {
                        match key.iter().find(|(k, _)| *k == ch) {
                            Some((_, ing)) => write_ingredient_slot_display(write, ing, version)?,
                            None => write_empty_slot_display(write, version)?,
                        }
                    }
                    result
                }
                CraftingRecipeTypes::CraftingShapeless {
                    ingredients,
                    result,
                    ..
                } => {
                    write.write_var_int(&VarInt(RECIPE_DISPLAY_SHAPELESS))?;
                    write.write_var_int(&VarInt(ingredients.len() as i32))?;
                    for ing in *ingredients {
                        write_ingredient_slot_display(write, ing, version)?;
                    }
                    result
                }
                CraftingRecipeTypes::CraftingTransmute {
                    input,
                    material,
                    result,
                    ..
                } => {
                    // Shown as shapeless with 2 ingredients
                    write.write_var_int(&VarInt(RECIPE_DISPLAY_SHAPELESS))?;
                    write.write_var_int(&VarInt(2))?;
                    write_ingredient_slot_display(write, input, version)?;
                    write_ingredient_slot_display(write, material, version)?;
                    result
                }
                // `displayed_recipes` leaves these out, they have no useful display
                CraftingRecipeTypes::CraftingDecoratedPot { .. }
                | CraftingRecipeTypes::CraftingSpecial { .. } => return Ok(()),
            };
            write_result_slot_display(write, result, version)?;
            write_item_slot_display(write, &Item::CRAFTING_TABLE, version)
        }
        DisplayedRecipe::AddedCrafting(recipe) => {
            let result = match recipe {
                OwnedCraftingRecipe::Shaped {
                    pattern,
                    key,
                    result,
                    ..
                } => {
                    let height = pattern.len() as i32;
                    let width = pattern.first().map_or(0, String::len) as i32;
                    write_shaped_display_start(write, width, height)?;
                    for ch in pattern.iter().flat_map(|row| row.chars()) {
                        match key.iter().find(|(k, _)| *k == ch) {
                            Some((_, ing)) => {
                                write_dynamic_ingredient_slot_display(write, ing, version)?;
                            }
                            None => write_empty_slot_display(write, version)?,
                        }
                    }
                    result
                }
                OwnedCraftingRecipe::Shapeless {
                    ingredients,
                    result,
                    ..
                } => {
                    write.write_var_int(&VarInt(RECIPE_DISPLAY_SHAPELESS))?;
                    write.write_var_int(&VarInt(ingredients.len() as i32))?;
                    for ing in ingredients {
                        write_dynamic_ingredient_slot_display(write, ing, version)?;
                    }
                    result
                }
            };
            write_dynamic_result_slot_display(write, result, version)?;
            write_item_slot_display(write, &Item::CRAFTING_TABLE, version)
        }
        DisplayedRecipe::Cooking(recipe) => {
            let station = match recipe {
                CookingRecipeType::Smelting(_) => &Item::FURNACE,
                CookingRecipeType::Blasting(_) => &Item::BLAST_FURNACE,
                CookingRecipeType::Smoking(_) => &Item::SMOKER,
                CookingRecipeType::CampfireCooking(_) => &Item::CAMPFIRE,
            };
            let cooking = recipe.recipe();
            write.write_var_int(&VarInt(RECIPE_DISPLAY_FURNACE))?;
            write_ingredient_slot_display(write, &cooking.ingredient, version)?;
            write_any_fuel_slot_display(write, version)?;
            write_result_slot_display(write, &cooking.result, version)?;
            write_item_slot_display(write, station, version)?;
            write.write_var_int(&VarInt(cooking.cookingtime))?;
            write.write_f32_be(cooking.experience)
        }
        DisplayedRecipe::AddedCooking(recipe) => {
            let (cooking, station) = match recipe {
                OwnedCookingRecipeType::Smelting(r) => (r, &Item::FURNACE),
                OwnedCookingRecipeType::Blasting(r) => (r, &Item::BLAST_FURNACE),
                OwnedCookingRecipeType::Smoking(r) => (r, &Item::SMOKER),
                OwnedCookingRecipeType::CampfireCooking(r) => (r, &Item::CAMPFIRE),
            };
            write.write_var_int(&VarInt(RECIPE_DISPLAY_FURNACE))?;
            write_dynamic_ingredient_slot_display(write, &cooking.ingredient, version)?;
            write_any_fuel_slot_display(write, version)?;
            write_dynamic_result_slot_display(write, &cooking.result, version)?;
            write_item_slot_display(write, station, version)?;
            write.write_var_int(&VarInt(cooking.cooking_time))?;
            write.write_f32_be(cooking.experience)
        }
    }
}

/// The ingredients follow, row by row.
fn write_shaped_display_start(
    write: &mut impl Write,
    width: i32,
    height: i32,
) -> Result<(), WritingError> {
    write.write_var_int(&VarInt(RECIPE_DISPLAY_SHAPED))?;
    write.write_var_int(&VarInt(width))?;
    write.write_var_int(&VarInt(height))?;
    write.write_var_int(&VarInt(width * height))
}

/// Writes the `craftingRequirements: Option<List<Ingredient>>` of the recipe (present).
///
/// An `Ingredient` cannot be empty, so the empty cells of a pattern are left out.
fn write_crafting_requirements(
    write: &mut impl Write,
    recipe: &DisplayedRecipe<'_>,
) -> Result<(), WritingError> {
    let (built_in, added): (Vec<&RecipeIngredientTypes>, Vec<&OwnedRecipeIngredient>) = match recipe
    {
        DisplayedRecipe::Crafting(recipe) => (
            match recipe {
                CraftingRecipeTypes::CraftingShaped { pattern, key, .. } => pattern
                    .iter()
                    .flat_map(|row| row.chars())
                    .filter_map(|ch| key.iter().find(|(k, _)| *k == ch))
                    .map(|(_, ing)| ing)
                    .collect(),
                CraftingRecipeTypes::CraftingShapeless { ingredients, .. } => {
                    ingredients.iter().collect()
                }
                CraftingRecipeTypes::CraftingTransmute {
                    input, material, ..
                } => vec![input, material],
                CraftingRecipeTypes::CraftingDecoratedPot { .. }
                | CraftingRecipeTypes::CraftingSpecial { .. } => Vec::new(),
            },
            Vec::new(),
        ),
        DisplayedRecipe::Cooking(recipe) => (vec![&recipe.recipe().ingredient], Vec::new()),
        DisplayedRecipe::AddedCrafting(OwnedCraftingRecipe::Shaped { pattern, key, .. }) => (
            Vec::new(),
            pattern
                .iter()
                .flat_map(|row| row.chars())
                .filter_map(|ch| key.iter().find(|(k, _)| *k == ch))
                .map(|(_, ing)| ing)
                .collect(),
        ),
        DisplayedRecipe::AddedCrafting(OwnedCraftingRecipe::Shapeless { ingredients, .. }) => {
            (Vec::new(), ingredients.iter().collect())
        }
        DisplayedRecipe::AddedCooking(
            OwnedCookingRecipeType::Smelting(r)
            | OwnedCookingRecipeType::Blasting(r)
            | OwnedCookingRecipeType::Smoking(r)
            | OwnedCookingRecipeType::CampfireCooking(r),
        ) => (Vec::new(), vec![&r.ingredient]),
    };
    write.write_bool(true)?;
    write.write_var_int(&VarInt((built_in.len() + added.len()) as i32))?;
    for ingredient in built_in {
        write_ingredient_holderset(write, ingredient)?;
    }
    for ingredient in added {
        write_dynamic_ingredient_holderset(write, ingredient)?;
    }
    Ok(())
}

impl ClientPacket for CRecipeBookAdd<'_> {
    fn write_packet_data(
        &self,
        write: impl Write,
        version: &JavaMinecraftVersion,
    ) -> Result<(), WritingError> {
        let recipes = (self.dynamic_recipes, &HashSet::new());
        write_recipes(write, *version, self.replace, recipes, None)
    }
}

impl ClientPacket for CRecipeBookGive<'_> {
    fn write_packet_data(
        &self,
        write: impl Write,
        version: &JavaMinecraftVersion,
    ) -> Result<(), WritingError> {
        let recipes = (&*self.recipes.added, &self.recipes.removed);
        write_recipes(write, *version, self.replace, recipes, self.display_ids)
    }
}

/// Writes all recipes, or only those with the `wanted` display ids. The others still count
/// for the numbers of the recipes and groups.
fn write_recipes(
    mut write: impl Write,
    version: JavaMinecraftVersion,
    replace: bool,
    (added, removed): (&[DynamicRecipe], &HashSet<String>),
    wanted: Option<&[VarInt]>,
) -> Result<(), WritingError> {
    // Entry count (VarInt)
    let is_wanted = |id| wanted.is_none_or(|wanted| wanted.contains(&VarInt(id)));
    let total = displayed(added, removed)
        .filter(|(display_id, _)| is_wanted(*display_id))
        .count();
    write.write_var_int(&VarInt(total as i32))?;

    let mut group_ids: HashMap<&str, i32> = HashMap::new();

    for (display_id, recipe) in displayed(added, removed) {
        let group_id = recipe.group().map(|group| {
            let next_id = group_ids.len() as i32;
            *group_ids.entry(group).or_insert(next_id)
        });
        if !is_wanted(display_id) {
            continue;
        }
        write.write_var_int(&VarInt(display_id))?;
        write_recipe_display(&mut write, &recipe, version)?;
        write_optional_var_int(&mut write, group_id)?;
        write.write_var_int(&VarInt(recipe.book_category()))?;
        write_crafting_requirements(&mut write, &recipe)?;
        write.write_u8(entry_flags(replace, recipe.show_notification(), !replace))?;
    }

    // replace flag
    write.write_bool(replace)?;
    Ok(())
}

/// The stacks that the recipe book shows for the ingredient.
fn shown_stacks(ingredient: &StackIngredient) -> Vec<ItemStack> {
    if let Some(IngredientComponents::Exact(stacks)) = &ingredient.components {
        return stacks
            .iter()
            .map(|stack| stack.copy_with_count(ingredient.count))
            .collect();
    }
    let items = match ingredient.items.items() {
        OwnedRecipeIngredient::Tagged(tag) => resolve_item_tag(tag).unwrap_or_default(),
        OwnedRecipeIngredient::Simple(id) => Item::from_registry_key(id).into_iter().collect(),
        OwnedRecipeIngredient::OneOf(ids) => ids
            .iter()
            .filter_map(|id| Item::from_registry_key(id))
            .collect(),
        OwnedRecipeIngredient::Stack(_) => Vec::new(),
    };
    items
        .into_iter()
        .map(|item| {
            let mut stack = ItemStack::new(ingredient.count, item);
            if let Some(IngredientComponents::Of(components)) = &ingredient.components {
                stack.patch.clone_from(&components.patch);
            }
            stack
        })
        .collect()
}

fn write_dynamic_ingredient_slot_display(
    write: &mut impl Write,
    ingredient: &crate::codec::recipe::OwnedRecipeIngredient,
    version: JavaMinecraftVersion,
) -> Result<(), WritingError> {
    match ingredient {
        crate::codec::recipe::OwnedRecipeIngredient::Stack(ingredient) => {
            let stacks = shown_stacks(ingredient);
            match stacks.as_slice() {
                [] => write_empty_slot_display(write, version)?,
                [stack] => write_stack_slot_display(write, stack.clone(), version)?,
                stacks => {
                    write.write_var_int(&VarInt(SLOT_DISPLAY_COMPOSITE as i32))?;
                    write.write_var_int(&VarInt(stacks.len() as i32))?;
                    for stack in stacks {
                        write_stack_slot_display(write, stack.clone(), version)?;
                    }
                }
            }
        }
        crate::codec::recipe::OwnedRecipeIngredient::Simple(id) => {
            let key = id.strip_prefix("minecraft:").unwrap_or(id);
            if let Some(item) = Item::from_registry_key(key) {
                write_item_slot_display(write, item, version)?;
            } else {
                write_empty_slot_display(write, version)?;
            }
        }
        crate::codec::recipe::OwnedRecipeIngredient::Tagged(tag) => {
            if let Some(items) = resolve_item_tag(tag) {
                if items.len() == 1 {
                    write_item_slot_display(write, items[0], version)?;
                } else {
                    write.write_var_int(&VarInt(SLOT_DISPLAY_COMPOSITE as i32))?;
                    write.write_var_int(&VarInt(items.len() as i32))?;
                    for item in &items {
                        write_item_slot_display(write, item, version)?;
                    }
                }
            } else {
                write_empty_slot_display(write, version)?;
            }
        }
        crate::codec::recipe::OwnedRecipeIngredient::OneOf(ids) => {
            let items: Vec<&Item> = ids
                .iter()
                .filter_map(|id| {
                    let key = id.strip_prefix("minecraft:").unwrap_or(id);
                    Item::from_registry_key(key)
                })
                .collect();

            if items.is_empty() {
                write_empty_slot_display(write, version)?;
            } else if items.len() == 1 {
                write_item_slot_display(write, items[0], version)?;
            } else {
                write.write_var_int(&VarInt(SLOT_DISPLAY_COMPOSITE as i32))?;
                write.write_var_int(&VarInt(items.len() as i32))?;
                for item in &items {
                    write_item_slot_display(write, item, version)?;
                }
            }
        }
    }
    Ok(())
}

fn write_dynamic_ingredient_holderset(
    write: &mut impl Write,
    ingredient: &crate::codec::recipe::OwnedRecipeIngredient,
) -> Result<(), WritingError> {
    match ingredient {
        crate::codec::recipe::OwnedRecipeIngredient::Stack(ingredient) => {
            write_dynamic_ingredient_holderset(write, &ingredient.items)?;
        }
        crate::codec::recipe::OwnedRecipeIngredient::Simple(id) => {
            let key = id.strip_prefix("minecraft:").unwrap_or(id);
            write.write_var_int(&VarInt(2))?;
            if let Some(item) = Item::from_registry_key(key) {
                write.write_var_int(&VarInt(item.base().id as i32))?;
            } else {
                write.write_var_int(&VarInt(0))?;
            }
        }
        crate::codec::recipe::OwnedRecipeIngredient::Tagged(tag) => {
            if let Some(items) = resolve_item_tag(tag) {
                write.write_var_int(&VarInt(items.len() as i32 + 1))?;
                for item in &items {
                    write.write_var_int(&VarInt(item.base().id as i32))?;
                }
            } else {
                let tag = tag.strip_prefix('#').unwrap_or(tag);
                let full_tag = if tag.contains(':') {
                    tag.to_string()
                } else {
                    format!("minecraft:{tag}")
                };
                write.write_var_int(&VarInt(0))?;
                write.write_string(&full_tag)?;
            }
        }
        crate::codec::recipe::OwnedRecipeIngredient::OneOf(ids) => {
            let items: Vec<i32> = ids
                .iter()
                .filter_map(|id| {
                    let key = id.strip_prefix("minecraft:").unwrap_or(id);
                    Item::from_registry_key(key).map(|item| item.base().id as i32)
                })
                .collect();
            if items.is_empty() {
                write.write_var_int(&VarInt(2))?;
                write.write_var_int(&VarInt(0))?;
            } else {
                write.write_var_int(&VarInt(items.len() as i32 + 1))?;
                for id in &items {
                    write.write_var_int(&VarInt(*id))?;
                }
            }
        }
    }
    Ok(())
}

fn write_dynamic_result_slot_display(
    write: &mut impl Write,
    result: &crate::codec::recipe::OwnedRecipeResult,
    version: JavaMinecraftVersion,
) -> Result<(), WritingError> {
    if let Some(stack) = &result.stack {
        return write_stack_slot_display(write, stack.clone(), version);
    }
    let key = result
        .item_id
        .strip_prefix("minecraft:")
        .unwrap_or(&result.item_id);
    if let Some(item) = Item::from_registry_key(key) {
        write_item_stack_slot_display(write, item, result.count, version)?;
    } else {
        write_empty_slot_display(write, version)?;
    }
    Ok(())
}

/// Writes the stonecutter list of `UPDATE_RECIPES`.
///
/// The client picks an option by its index in the list for its input, so the order must match
/// `get_stonecutter_recipes` in `puffkin-inventory`.
pub(super) fn write_stonecutter_recipes(
    write: &mut impl Write,
    recipes: &Recipes,
    version: JavaMinecraftVersion,
) -> Result<(), WritingError> {
    let built_in = RECIPES_STONECUTTING
        .iter()
        .filter(|recipe| recipes.has_built_in(recipe.recipe_id));
    let dynamic: Vec<_> = recipes
        .added
        .iter()
        .filter_map(|recipe| match recipe {
            DynamicRecipe::Stonecutting(recipe) => Some(recipe),
            _ => None,
        })
        // An unknown tag never matches on the server, listing it would shift the client's indices.
        .filter(|recipe| {
            !matches!(
                recipe.ingredient.items(),
                crate::codec::recipe::OwnedRecipeIngredient::Tagged(tag)
                    if resolve_item_tag(tag).is_none()
            )
        })
        .collect();
    let count = built_in.clone().count() + dynamic.len();
    write.write_var_int(&VarInt(count as i32))?;
    for recipe in built_in {
        write_ingredient_holderset(write, &recipe.ingredient)?;
        write_result_slot_display(write, &recipe.result, version)?;
    }
    for recipe in dynamic {
        write_dynamic_ingredient_holderset(write, &recipe.ingredient)?;
        write_dynamic_result_slot_display(write, &recipe.result, version)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn air_result_writes_the_empty_slot_display() {
        let result = RecipeResultStruct {
            id: "minecraft:air",
            count: 1,
            components: &[],
        };
        for version in [JavaMinecraftVersion::V_1_21_2, JavaMinecraftVersion::V_26_4] {
            let mut bytes = Vec::new();
            write_result_slot_display(&mut bytes, &result, version).unwrap();
            assert_eq!(bytes, [SLOT_DISPLAY_EMPTY as u8]);
        }
    }

    #[test]
    fn removed_recipes_are_left_out_without_renumbering_the_others() {
        let numbers = |recipes: &Recipes| -> HashMap<String, i32> {
            displayed_recipes(recipes)
                .filter_map(|(number, recipe)| match recipe {
                    DisplayedRecipe::Crafting(recipe) => {
                        Some((recipe.recipe_id().to_owned(), number))
                    }
                    DisplayedRecipe::Cooking(recipe) => {
                        Some((recipe.recipe().recipe_id.to_owned(), number))
                    }
                    _ => None,
                })
                .collect()
        };
        let mut recipes = Recipes::default();
        let mut expected = numbers(&recipes);
        for id in ["minecraft:oak_planks", "minecraft:glass"] {
            assert!(expected.remove(id).is_some());
            recipes.removed.insert(id.to_owned());
        }
        assert_eq!(numbers(&recipes), expected);

        let mut book = Vec::new();
        CRecipeBookGive::all(&recipes, true)
            .write_packet_data(&mut book, &JavaMinecraftVersion::V_26_4)
            .unwrap();
        let sent = VarInt::decode(&mut book.as_slice()).unwrap().0;
        assert_eq!(sent as usize, expected.len());
    }

    #[test]
    fn vanilla_recipes_serialize_for_every_recipe_book_version() {
        let packet = CRecipeBookAdd::new(true, &[]);
        for version in [JavaMinecraftVersion::V_1_21_2, JavaMinecraftVersion::V_26_4] {
            packet.write_packet_data(Vec::new(), &version).unwrap();
        }
    }
}
