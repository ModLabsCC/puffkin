use std::collections::BTreeSet;

use puffkin_data::item::Item;
use puffkin_data::potion_brewing::BREWING_RECIPES;
use puffkin_data::recipes::{
    CookingRecipeKind, RECIPES_COOKING, RECIPES_SMITHING_TRANSFORM, RECIPES_SMITHING_TRIM,
    RecipeIngredientTypes,
};
use puffkin_data::tag::{RegistryKey, get_tag_ids};
use puffkin_protocol::codec::recipe::{
    DynamicRecipe, OwnedCookingRecipeType, OwnedRecipeIngredient, Recipes,
};

/// Vanilla `RecipePropertySet`: the items that recipes accept in one kind of input slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecipePropertySet {
    SmithingTemplate,
    SmithingBase,
    SmithingAddition,
    FurnaceInput,
    BlastFurnaceInput,
    SmokerInput,
    CampfireInput,
    BrewingInputs,
    BrewingReagents,
}

impl RecipePropertySet {
    pub const ALL: [Self; 9] = [
        Self::SmithingTemplate,
        Self::SmithingBase,
        Self::SmithingAddition,
        Self::FurnaceInput,
        Self::BlastFurnaceInput,
        Self::SmokerInput,
        Self::CampfireInput,
        Self::BrewingInputs,
        Self::BrewingReagents,
    ];

    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::SmithingTemplate => "minecraft:smithing_template",
            Self::SmithingBase => "minecraft:smithing_base",
            Self::SmithingAddition => "minecraft:smithing_addition",
            Self::FurnaceInput => "minecraft:furnace_input",
            Self::BlastFurnaceInput => "minecraft:blast_furnace_input",
            Self::SmokerInput => "minecraft:smoker_input",
            Self::CampfireInput => "minecraft:campfire_input",
            Self::BrewingInputs => "minecraft:brewing_input",
            Self::BrewingReagents => "minecraft:brewing_reagent",
        }
    }

    /// Collects the sorted item ids from all recipes.
    #[must_use]
    pub fn items(self, recipes: &Recipes) -> Vec<u16> {
        let mut items = BTreeSet::new();
        self.add_builtin(recipes, &mut items);
        for recipe in &recipes.added {
            self.add_dynamic(recipe, &mut items);
        }
        items.into_iter().collect()
    }

    fn add_builtin(self, recipes: &Recipes, items: &mut BTreeSet<u16>) {
        match self {
            Self::SmithingTemplate | Self::SmithingBase | Self::SmithingAddition => {
                let transforms = RECIPES_SMITHING_TRANSFORM
                    .iter()
                    .filter(|r| recipes.has_built_in(r.recipe_id))
                    .map(|r| (&r.template, &r.base, &r.addition));
                let trims = RECIPES_SMITHING_TRIM
                    .iter()
                    .filter(|r| recipes.has_built_in(r.recipe_id))
                    .map(|r| (&r.template, &r.base, &r.addition));
                for (template, base, addition) in transforms.chain(trims) {
                    add_builtin_ingredient(
                        items,
                        match self {
                            Self::SmithingTemplate => template,
                            Self::SmithingBase => base,
                            _ => addition,
                        },
                    );
                }
            }
            Self::FurnaceInput
            | Self::BlastFurnaceInput
            | Self::SmokerInput
            | Self::CampfireInput => {
                for recipe in RECIPES_COOKING {
                    let r = recipe.recipe();
                    if self.is_cooked_by(CookingRecipeKind::from(recipe))
                        && recipes.has_built_in(r.recipe_id)
                    {
                        add_builtin_ingredient(items, &r.ingredient);
                    }
                }
            }
            Self::BrewingInputs | Self::BrewingReagents => {
                let brewing = BREWING_RECIPES
                    .iter()
                    .filter(|r| recipes.has_built_in(r.recipe_id));
                items.extend(brewing.map(|r| match self {
                    Self::BrewingInputs => r.from_item.id,
                    _ => r.ingredient.id,
                }));
            }
        }
    }

    fn add_dynamic(self, recipe: &DynamicRecipe, items: &mut BTreeSet<u16>) {
        let ingredient = match (self, recipe) {
            (Self::SmithingTemplate, DynamicRecipe::SmithingTransform(r)) => r.template.as_ref(),
            (Self::SmithingBase, DynamicRecipe::SmithingTransform(r)) => Some(&r.base),
            (Self::SmithingAddition, DynamicRecipe::SmithingTransform(r)) => r.addition.as_ref(),
            (Self::SmithingTemplate, DynamicRecipe::SmithingTrim(r)) => Some(&r.template),
            (Self::SmithingBase, DynamicRecipe::SmithingTrim(r)) => Some(&r.base),
            (Self::SmithingAddition, DynamicRecipe::SmithingTrim(r)) => Some(&r.addition),
            (Self::FurnaceInput, DynamicRecipe::Cooking(OwnedCookingRecipeType::Smelting(r)))
            | (
                Self::BlastFurnaceInput,
                DynamicRecipe::Cooking(OwnedCookingRecipeType::Blasting(r)),
            )
            | (Self::SmokerInput, DynamicRecipe::Cooking(OwnedCookingRecipeType::Smoking(r)))
            | (
                Self::CampfireInput,
                DynamicRecipe::Cooking(OwnedCookingRecipeType::CampfireCooking(r)),
            ) => Some(&r.ingredient),
            (Self::BrewingInputs, DynamicRecipe::Brewing(r)) => {
                add_items(items, [r.input_item.as_str()]);
                None
            }
            (Self::BrewingReagents, DynamicRecipe::Brewing(r)) => {
                add_items(items, [r.reagent.as_str()]);
                None
            }
            _ => None,
        };
        match ingredient {
            Some(OwnedRecipeIngredient::Simple(id)) => add_items(items, [id.as_str()]),
            Some(OwnedRecipeIngredient::Tagged(tag)) => add_tag(items, tag),
            Some(OwnedRecipeIngredient::OneOf(ids)) => {
                add_items(items, ids.iter().map(String::as_str));
            }
            None => {}
        }
    }

    const fn is_cooked_by(self, kind: CookingRecipeKind) -> bool {
        matches!(
            (self, kind),
            (Self::FurnaceInput, CookingRecipeKind::Smelting)
                | (Self::BlastFurnaceInput, CookingRecipeKind::Blasting)
                | (Self::SmokerInput, CookingRecipeKind::Smoking)
                | (Self::CampfireInput, CookingRecipeKind::CampfireCooking)
        )
    }
}

fn add_builtin_ingredient(items: &mut BTreeSet<u16>, ingredient: &RecipeIngredientTypes) {
    match ingredient {
        RecipeIngredientTypes::Simple(id) => add_items(items, [*id]),
        RecipeIngredientTypes::Tagged(tag) => add_tag(items, tag),
        RecipeIngredientTypes::OneOf(ids) => add_items(items, ids.iter().copied()),
    }
}

fn add_tag(items: &mut BTreeSet<u16>, tag: &str) {
    if let Some(ids) = get_tag_ids(RegistryKey::Item, tag.trim_start_matches('#')) {
        items.extend(ids.iter().copied());
    }
}

fn add_items<'a>(items: &mut BTreeSet<u16>, ids: impl IntoIterator<Item = &'a str>) {
    items.extend(
        ids.into_iter()
            .filter_map(|id| Item::from_registry_key(id).map(|item| item.id)),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use puffkin_protocol::codec::recipe::OwnedBrewingRecipe;

    #[test]
    fn property_sets_cover_built_in_and_datapack_recipes() {
        for (set, accepted, rejected) in [
            (
                RecipePropertySet::SmithingTemplate,
                &Item::NETHERITE_UPGRADE_SMITHING_TEMPLATE,
                &Item::DIAMOND_SWORD,
            ),
            (
                RecipePropertySet::SmithingBase,
                &Item::DIAMOND_SWORD,
                &Item::NETHERITE_INGOT,
            ),
            (
                RecipePropertySet::SmithingAddition,
                &Item::NETHERITE_INGOT,
                &Item::DIAMOND_SWORD,
            ),
            (
                RecipePropertySet::FurnaceInput,
                &Item::COBBLESTONE,
                &Item::STICK,
            ),
            (
                RecipePropertySet::BlastFurnaceInput,
                &Item::RAW_IRON,
                &Item::COBBLESTONE,
            ),
            (RecipePropertySet::SmokerInput, &Item::BEEF, &Item::RAW_IRON),
            (
                RecipePropertySet::CampfireInput,
                &Item::BEEF,
                &Item::RAW_IRON,
            ),
            (
                RecipePropertySet::BrewingReagents,
                &Item::NETHER_WART,
                &Item::STICK,
            ),
        ] {
            let items = set.items(&Recipes::default());
            assert!(items.contains(&accepted.id), "{}", set.id());
            assert!(!items.contains(&rejected.id), "{}", set.id());
        }

        let brewing = DynamicRecipe::Brewing(OwnedBrewingRecipe {
            recipe_id: "test:brewing".into(),
            input_item: "minecraft:honey_bottle".into(),
            input_potion: None,
            reagent: "minecraft:stick".into(),
            output_item: "minecraft:potion".into(),
            output_potion: None,
        });
        let recipes = Recipes {
            added: vec![brewing],
            removed: ["minecraft:netherite_sword_smithing".into()].into(),
        };
        let bases = RecipePropertySet::SmithingBase.items(&recipes);
        assert!(!bases.contains(&Item::DIAMOND_SWORD.id));
        assert!(bases.contains(&Item::DIAMOND_AXE.id));
        assert!(
            RecipePropertySet::BrewingInputs
                .items(&recipes)
                .contains(&Item::HONEY_BOTTLE.id)
        );
        assert!(
            RecipePropertySet::BrewingReagents
                .items(&recipes)
                .contains(&Item::STICK.id)
        );
    }
}
