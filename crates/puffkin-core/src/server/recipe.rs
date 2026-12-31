use std::collections::{BTreeSet, HashSet};
use std::mem::discriminant;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, PoisonError, RwLock};

use puffkin_data::data_component_impl::PotionContentsImpl;
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::potion::Potion;
use puffkin_data::potion_brewing::{BREWING_RECIPES, BrewingRecipe};
use puffkin_data::recipes::{
    CookingRecipe, CookingRecipeKind, CookingRecipeType, CraftingRecipeTypes, RECIPES_COOKING,
    RECIPES_CRAFTING, RECIPES_SMITHING_TRANSFORM, RECIPES_SMITHING_TRIM, RECIPES_STONECUTTING,
    RecipeCategoryTypes, SmithingTransformRecipe, SmithingTrimRecipe, StonecutterRecipe,
    cooking_recipes_with_ingredient, get_recipe_experience,
};
use puffkin_data::trim_pattern::TrimPattern;
use puffkin_inventory::crafting::crafting_screen_handler::RecipeResult;
use puffkin_inventory::crafting::recipe_property_set::RecipePropertySet;
use puffkin_inventory::crafting::recipe_provider::RecipeProvider;
pub use puffkin_protocol::codec::recipe::DynamicRecipe;
use puffkin_protocol::codec::recipe::{
    OwnedBrewingRecipe, OwnedCookingRecipe, OwnedCookingRecipeType, OwnedCraftingRecipe,
    OwnedRecipeIngredient, OwnedSmithingTransformRecipe, OwnedSmithingTrimRecipe,
    OwnedSpecialCraftingRecipe, OwnedStonecutterRecipe, Recipes,
};
use puffkin_protocol::java::client::play::CUpdateRecipes;
use puffkin_protocol::ser::WritingError;

use crate::world::World;

/// What a furnace, smoker, blast furnace or campfire makes of an item.
pub enum Cooking {
    BuiltIn(&'static CookingRecipe),
    /// Of a data pack or plugin.
    Added(OwnedCookingRecipe),
}

impl Cooking {
    /// The recipe for `stack` in `world`.
    #[must_use]
    pub fn find(world: Option<&World>, stack: &ItemStack, kind: CookingRecipeKind) -> Option<Self> {
        if stack.is_empty() {
            return None;
        }
        Self::find_in(&recipes_of(world), stack, kind)
    }

    fn find_in(recipes: &Recipes, stack: &ItemStack, kind: CookingRecipeKind) -> Option<Self> {
        let built_in = || {
            cooking_recipes_with_ingredient(stack.item, kind)
                .find(|recipe| recipes.has_built_in(recipe.recipe_id))
        };
        recipes.find(
            || built_in().map(Self::BuiltIn),
            |recipe| {
                let (recipe, of) = cooking(recipe)?;
                (of == kind && recipe.ingredient.matches(stack))
                    .then(|| Self::Added(recipe.clone()))
            },
        )
    }

    /// Whether the item can be cooked, if there is enough of it.
    #[must_use]
    pub fn accepts(world: Option<&World>, item: &Item, kind: CookingRecipeKind) -> bool {
        let recipes = recipes_of(world);
        cooking_recipes_with_ingredient(item, kind)
            .any(|recipe| recipes.has_built_in(recipe.recipe_id))
            || recipes
                .added
                .iter()
                .filter_map(cooking)
                .any(|(recipe, of)| of == kind && recipe.ingredient.match_item(item))
    }

    /// The experience that the recipe `id` gives.
    #[must_use]
    pub fn experience(world: Option<&World>, id: &str) -> Option<f32> {
        cooking_experience(&recipes_of(world), id).or_else(|| get_recipe_experience(id))
    }

    #[must_use]
    pub fn id(&self) -> &str {
        match self {
            Self::BuiltIn(recipe) => recipe.recipe_id,
            Self::Added(recipe) => &recipe.recipe_id,
        }
    }

    /// How many items it takes.
    #[must_use]
    pub const fn ingredient_count(&self) -> u8 {
        match self {
            Self::BuiltIn(_) => 1,
            Self::Added(recipe) => recipe.ingredient.count(),
        }
    }

    /// The time it takes in ticks.
    #[must_use]
    pub const fn time(&self) -> i32 {
        match self {
            Self::BuiltIn(recipe) => recipe.cookingtime,
            Self::Added(recipe) => recipe.cooking_time,
        }
    }

    /// Empty if there is no such item.
    #[must_use]
    pub fn result(&self) -> ItemStack {
        match self {
            Self::BuiltIn(recipe) => ItemStack::from(&recipe.result),
            Self::Added(recipe) => RecipeResult::from_owned(&recipe.result).to_item_stack(),
        }
    }
}

/// What a brewing stand makes of a bottle.
pub enum Brewing {
    BuiltIn(&'static BrewingRecipe),
    /// Of a data pack or plugin.
    Added(OwnedBrewingRecipe),
}

impl Brewing {
    #[must_use]
    pub fn find(world: &World, bottle: &ItemStack, ingredient: &ItemStack) -> Option<Self> {
        if bottle.is_empty() || ingredient.is_empty() {
            return None;
        }
        Self::find_in(&recipes_of(Some(world)), bottle, ingredient)
    }

    fn find_in(recipes: &Recipes, bottle: &ItemStack, ingredient: &ItemStack) -> Option<Self> {
        let potion = bottle
            .get_data_component::<PotionContentsImpl>()
            .and_then(|contents| contents.potion_id);
        let built_in = || {
            BREWING_RECIPES.iter().find(|recipe| {
                recipe.from_item().id == bottle.item.id
                    && recipe.ingredient().id == ingredient.item.id
                    && potion == Some(recipe.from_potion().id.into())
                    && recipes.has_built_in(recipe.recipe_id)
            })
        };
        let is_potion = |name: &String| {
            let needed = Potion::from_name(name.strip_prefix("minecraft:").unwrap_or(name));
            needed.is_some_and(|needed| potion == Some(needed.id.into()))
        };
        recipes.find(
            || built_in().map(Self::BuiltIn),
            |recipe| {
                let DynamicRecipe::Brewing(recipe) = recipe else {
                    return None;
                };
                (recipe.input.matches(bottle)
                    && recipe.reagent.matches(ingredient)
                    && recipe
                        .input_potions
                        .as_ref()
                        .is_none_or(|potions| potions.iter().any(is_potion)))
                .then(|| Self::Added(recipe.clone()))
            },
        )
    }

    /// How many of the ingredient it takes.
    #[must_use]
    pub const fn ingredient_count(&self) -> u8 {
        match self {
            Self::BuiltIn(_) => 1,
            Self::Added(recipe) => recipe.reagent.count(),
        }
    }

    /// The bottle afterwards.
    #[must_use]
    pub fn result(&self) -> ItemStack {
        match self {
            Self::BuiltIn(recipe) => {
                let mut result = ItemStack::new(1, recipe.to_item());
                result.set_data_component(PotionContentsImpl {
                    potion_id: Some(recipe.to_potion().id.into()),
                    custom_color: None,
                    custom_effects: Vec::new(),
                    custom_name: None,
                });
                result
            }
            Self::Added(recipe) => recipe.output.clone(),
        }
    }
}

fn recipes_of(world: Option<&World>) -> Arc<Recipes> {
    world
        .and_then(|world| world.server.upgrade())
        .map_or_else(Arc::default, |server| server.recipe_manager.recipes())
}

const fn cooking(recipe: &DynamicRecipe) -> Option<(&OwnedCookingRecipe, CookingRecipeKind)> {
    let DynamicRecipe::Cooking(recipe) = recipe else {
        return None;
    };
    Some(match recipe {
        OwnedCookingRecipeType::Blasting(r) => (r, CookingRecipeKind::Blasting),
        OwnedCookingRecipeType::Smelting(r) => (r, CookingRecipeKind::Smelting),
        OwnedCookingRecipeType::Smoking(r) => (r, CookingRecipeKind::Smoking),
        OwnedCookingRecipeType::CampfireCooking(r) => (r, CookingRecipeKind::CampfireCooking),
    })
}

fn cooking_experience(recipes: &Recipes, id: &str) -> Option<f32> {
    let mut added = recipes.added.iter().filter_map(cooking);
    let (recipe, _) = added.find(|(recipe, _)| recipe.recipe_id == id)?;
    Some(recipe.experience)
}

fn have_same_type(a: &DynamicRecipe, b: &DynamicRecipe) -> bool {
    match (a, b) {
        (DynamicRecipe::Cooking(a), DynamicRecipe::Cooking(b)) => {
            discriminant(a) == discriminant(b)
        }
        _ => discriminant(a) == discriminant(b),
    }
}

/// The recipes of the server.
#[derive(Default)]
pub struct RecipeManager {
    state: RwLock<State>,
    changed: AtomicBool,
}

#[derive(Default)]
struct State {
    recipes: Arc<Recipes>,
    /// What plugins added and removed, which a reload keeps.
    added_by_plugins: HashSet<String>,
    removed_by_plugins: HashSet<String>,
}

impl State {
    fn add(&mut self, recipe: DynamicRecipe) {
        let recipes = Arc::make_mut(&mut self.recipes);
        if let Some(id) = recipe.recipe_id() {
            recipes
                .added
                .retain(|added| added.recipe_id() != Some(id) || !have_same_type(added, &recipe));
            recipes.removed.insert(id.to_owned());
            self.added_by_plugins.insert(id.to_owned());
            self.removed_by_plugins.remove(id);
        }
        recipes.added.push(recipe);
    }

    fn remove(&mut self, id: &str) {
        let recipes = Arc::make_mut(&mut self.recipes);
        recipes.added.retain(|added| added.recipe_id() != Some(id));
        recipes.removed.insert(id.to_owned());
        self.added_by_plugins.remove(id);
        self.removed_by_plugins.insert(id.to_owned());
    }
}

impl RecipeManager {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn change<T>(&self, change: impl FnOnce(&mut State) -> T) -> T {
        let mut state = self.state.write().unwrap_or_else(PoisonError::into_inner);
        let result = change(&mut state);
        self.changed.store(true, Ordering::Release);
        result
    }

    /// Whether the recipes changed since the last call.
    pub(crate) fn take_changed(&self) -> bool {
        self.changed.load(Ordering::Relaxed) && self.changed.swap(false, Ordering::Acquire)
    }

    /// Adds a recipe of a plugin. It replaces the one with the same id, also one of the game.
    /// Only plugins can use one id for several types, such as smelting and blasting.
    pub fn add_recipe(&self, recipe: DynamicRecipe) {
        self.add_recipes([recipe]);
    }

    pub fn add_recipes(&self, new_recipes: impl IntoIterator<Item = DynamicRecipe>) {
        self.change(|state| new_recipes.into_iter().for_each(|recipe| state.add(recipe)));
    }

    /// Like [`Self::add_recipe`], but also replaces recipes of another type with the same id.
    pub fn replace_recipe(&self, recipe: DynamicRecipe) {
        self.change(|state| {
            if let Some(id) = recipe.recipe_id() {
                state.remove(id);
            }
            state.add(recipe);
        });
    }

    /// Removes the recipe of that id, also one of the game. `false` when there is none.
    pub fn remove_recipe(&self, id: &str) -> bool {
        if !self.has_recipe(id) {
            return false;
        }
        self.change(|state| state.remove(id));
        true
    }

    fn has_recipe(&self, id: &str) -> bool {
        self.recipe_ids().contains(id)
    }

    /// The ids of all recipes that can be used.
    #[must_use]
    pub fn recipe_ids(&self) -> BTreeSet<String> {
        let recipes = self.recipes();
        let built_in = BuiltInRecipe::all().map(BuiltInRecipe::id);
        let built_in = built_in.filter(|id| recipes.has_built_in(id));
        let added = recipes.added.iter().filter_map(DynamicRecipe::recipe_id);
        let mut ids: BTreeSet<_> = built_in.map(str::to_owned).collect();
        ids.extend(added.map(str::to_owned));
        ids
    }

    /// The recipe of that id, also one of the game.
    #[must_use]
    pub fn recipe(&self, id: &str) -> Option<DynamicRecipe> {
        let recipes = self.recipes();
        if recipes.has_built_in(id)
            && let Some(recipe) = BuiltInRecipe::all().find(|recipe| recipe.id() == id)
        {
            return Some(recipe.into());
        }
        let is_wanted = |recipe: &&DynamicRecipe| recipe.recipe_id() == Some(id);
        recipes.added.iter().find(is_wanted).cloned()
    }

    /// Replaces the recipes of data packs. `overridden` are the ids of all their recipe files, also
    /// of those that are not valid: like in vanilla, the game's own recipe is gone either way.
    pub fn set_recipes(&self, of_packs: Vec<DynamicRecipe>, overridden: HashSet<String>) {
        self.change(|state| {
            let is_of_plugin = |recipe: &DynamicRecipe| {
                recipe
                    .recipe_id()
                    .is_some_and(|id| state.added_by_plugins.contains(id))
            };
            let of_plugins = state.recipes.added.iter().filter(|r| is_of_plugin(r));
            let added = of_packs
                .into_iter()
                .filter(|recipe| {
                    !is_of_plugin(recipe)
                        && !recipe
                            .recipe_id()
                            .is_some_and(|id| state.removed_by_plugins.contains(id))
                })
                .chain(of_plugins.cloned())
                .collect();
            let mut removed = overridden;
            removed.extend(state.added_by_plugins.iter().cloned());
            removed.extend(state.removed_by_plugins.iter().cloned());
            state.recipes = Arc::new(Recipes { added, removed });
        });
    }
}

impl RecipeProvider for RecipeManager {
    fn recipes(&self) -> Arc<Recipes> {
        self.state
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .recipes
            .clone()
    }
}

/// One of the game's own recipes.
#[derive(Clone, Copy)]
pub enum BuiltInRecipe {
    Crafting(&'static CraftingRecipeTypes),
    Cooking(&'static CookingRecipeType),
    Stonecutting(&'static StonecutterRecipe),
    SmithingTransform(&'static SmithingTransformRecipe),
    SmithingTrim(&'static SmithingTrimRecipe),
    Brewing(&'static BrewingRecipe),
}

impl BuiltInRecipe {
    pub fn all() -> impl Iterator<Item = Self> {
        let crafting = RECIPES_CRAFTING.iter().map(Self::Crafting);
        crafting
            .chain(RECIPES_COOKING.iter().map(Self::Cooking))
            .chain(RECIPES_STONECUTTING.iter().map(Self::Stonecutting))
            .chain(
                RECIPES_SMITHING_TRANSFORM
                    .iter()
                    .map(Self::SmithingTransform),
            )
            .chain(RECIPES_SMITHING_TRIM.iter().map(Self::SmithingTrim))
            .chain(BREWING_RECIPES.iter().map(Self::Brewing))
    }

    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Crafting(recipe) => recipe.recipe_id(),
            Self::Cooking(recipe) => recipe.recipe().recipe_id,
            Self::Stonecutting(recipe) => recipe.recipe_id,
            Self::SmithingTransform(recipe) => recipe.recipe_id,
            Self::SmithingTrim(recipe) => recipe.recipe_id,
            Self::Brewing(recipe) => recipe.recipe_id,
        }
    }
}

impl From<BuiltInRecipe> for DynamicRecipe {
    fn from(recipe: BuiltInRecipe) -> Self {
        let recipe_id = recipe.id().to_owned();
        match recipe {
            BuiltInRecipe::Crafting(recipe) => owned_crafting(recipe_id, recipe),
            BuiltInRecipe::Cooking(recipe) => Self::Cooking(owned_cooking(recipe_id, recipe)),
            BuiltInRecipe::Stonecutting(recipe) => Self::Stonecutting(OwnedStonecutterRecipe {
                recipe_id,
                group: recipe.group.map(str::to_owned),
                ingredient: (&recipe.ingredient).into(),
                result: (&recipe.result).into(),
            }),
            BuiltInRecipe::SmithingTransform(recipe) => {
                Self::SmithingTransform(OwnedSmithingTransformRecipe {
                    recipe_id,
                    template: Some((&recipe.template).into()),
                    base: (&recipe.base).into(),
                    addition: Some((&recipe.addition).into()),
                    result: ItemStack::from(&recipe.result),
                })
            }
            BuiltInRecipe::SmithingTrim(recipe) => Self::SmithingTrim(OwnedSmithingTrimRecipe {
                recipe_id,
                template: (&recipe.template).into(),
                base: (&recipe.base).into(),
                addition: (&recipe.addition).into(),
                pattern: TrimPattern::from_name(recipe.pattern).unwrap_or(TrimPattern::Bolt),
            }),
            BuiltInRecipe::Brewing(recipe) => {
                let item = |item: &Item| OwnedRecipeIngredient::Simple(item.full_name().into());
                Self::Brewing(OwnedBrewingRecipe {
                    recipe_id,
                    input: item(recipe.from_item()),
                    input_potions: Some(vec![format!("minecraft:{}", recipe.from_potion().name)]),
                    reagent: item(recipe.ingredient()),
                    output: Brewing::BuiltIn(recipe).result(),
                })
            }
        }
    }
}

fn owned_crafting(recipe_id: String, recipe: &CraftingRecipeTypes) -> DynamicRecipe {
    let category = match recipe {
        CraftingRecipeTypes::CraftingShaped {
            category,
            group,
            show_notification,
            key,
            pattern,
            result,
            ..
        } => {
            return DynamicRecipe::Crafting(OwnedCraftingRecipe::Shaped {
                recipe_id: Some(recipe_id),
                category: category.clone(),
                group: group.map(str::to_owned),
                show_notification: *show_notification,
                key: key
                    .iter()
                    .map(|(symbol, of)| (*symbol, of.into()))
                    .collect(),
                pattern: pattern.iter().map(|row| (*row).to_owned()).collect(),
                result: result.into(),
            });
        }
        CraftingRecipeTypes::CraftingShapeless {
            category,
            group,
            ingredients,
            result,
            ..
        } => {
            return DynamicRecipe::Crafting(OwnedCraftingRecipe::Shapeless {
                recipe_id: Some(recipe_id),
                category: category.clone(),
                group: group.map(str::to_owned),
                show_notification: true,
                ingredients: ingredients.iter().map(Into::into).collect(),
                result: result.into(),
            });
        }
        CraftingRecipeTypes::CraftingTransmute { category, .. }
        | CraftingRecipeTypes::CraftingDecoratedPot { category, .. } => category.clone(),
        CraftingRecipeTypes::CraftingSpecial { .. } => RecipeCategoryTypes::Misc,
    };
    DynamicRecipe::SpecialCrafting(OwnedSpecialCraftingRecipe {
        recipe_id,
        category,
    })
}

fn owned_cooking(recipe_id: String, built_in: &CookingRecipeType) -> OwnedCookingRecipeType {
    let recipe = built_in.recipe();
    let recipe = OwnedCookingRecipe {
        recipe_id,
        category: recipe.category.clone(),
        group: recipe.group.map(str::to_owned),
        show_notification: true,
        ingredient: (&recipe.ingredient).into(),
        cooking_time: recipe.cookingtime,
        experience: recipe.experience,
        result: (&recipe.result).into(),
    };
    match built_in {
        CookingRecipeType::Blasting(_) => OwnedCookingRecipeType::Blasting(recipe),
        CookingRecipeType::Smelting(_) => OwnedCookingRecipeType::Smelting(recipe),
        CookingRecipeType::Smoking(_) => OwnedCookingRecipeType::Smoking(recipe),
        CookingRecipeType::CampfireCooking(_) => OwnedCookingRecipeType::CampfireCooking(recipe),
    }
}

/// Encodes the body of [`CUpdateRecipes`].
pub(crate) fn encode_update_recipes(recipes: &Recipes) -> Result<Vec<u8>, WritingError> {
    let item_sets = RecipePropertySet::ALL.map(|set| {
        let known_to_clients: BTreeSet<u16> = set
            .items(recipes)
            .into_iter()
            .filter_map(|id| Some(Item::from_id(id)?.base().id))
            .collect();
        (set.id(), known_to_clients.into_iter().collect())
    });
    CUpdateRecipes::encode(&item_sets, recipes)
}

#[cfg(test)]
mod tests {
    use puffkin_inventory::Inventory;
    use puffkin_inventory::crafting::crafting_inventory::CraftingInventory;
    use puffkin_inventory::crafting::crafting_screen_handler::match_crafting_recipe;
    use puffkin_inventory::entity_equipment::EntityEquipment;
    use puffkin_inventory::player::player_inventory::PlayerInventory;
    use puffkin_inventory::smithing_table_screen_handler::SmithingTableScreenHandler;
    use puffkin_inventory::stonecutter_screen_handler::get_stonecutter_recipes;
    use puffkin_protocol::codec::recipe::OwnedRecipeResult;
    use puffkin_util::published_mutex::PublishedMutex;

    use super::*;

    fn recipe(id: &str, ingredient: &str, result: &str) -> OwnedCookingRecipe {
        OwnedCookingRecipe {
            recipe_id: id.to_owned(),
            category: RecipeCategoryTypes::Misc,
            group: None,
            show_notification: true,
            ingredient: OwnedRecipeIngredient::Simple(ingredient.to_owned()),
            cooking_time: 50,
            experience: 1.5,
            result: OwnedRecipeResult {
                item_id: result.to_owned(),
                count: 2,
                stack: None,
            },
        }
    }

    #[test]
    fn plugins_replace_and_remove_recipes_which_a_reload_keeps() {
        const STEAK: &str = "minecraft:cooked_beef";
        const CHARCOAL: &str = "minecraft:charcoal";
        const GLASS: &str = "minecraft:glass";
        const STRENGTH: &str = "minecraft:brewing/potion_awkward_blaze_powder";
        let smelting = |id: &str, ingredient: &str, result: &str| {
            DynamicRecipe::Cooking(OwnedCookingRecipeType::Smelting(recipe(
                id, ingredient, result,
            )))
        };
        let manager = RecipeManager::new();
        let smelt = |item: &'static Item| {
            let stack = ItemStack::new(1, item);
            Cooking::find_in(&manager.recipes(), &stack, CookingRecipeKind::Smelting)
                .map(|recipe| recipe.result().item)
        };
        let mut awkward = ItemStack::new(1, &Item::POTION);
        awkward.set_data_component(PotionContentsImpl {
            potion_id: Some(Potion::AWKWARD.id.into()),
            custom_color: None,
            custom_effects: Vec::new(),
            custom_name: None,
        });
        let brew = || {
            let powder = ItemStack::new(1, &Item::BLAZE_POWDER);
            Brewing::find_in(&manager.recipes(), &awkward, &powder).is_some()
        };
        assert_eq!(smelt(&Item::BEEF), Some(&Item::COOKED_BEEF));
        assert!(brew());
        assert!(!manager.take_changed());

        assert!(!manager.remove_recipe("minecraft:no_such_recipe"));
        assert!(!manager.take_changed());
        for id in [STEAK, STRENGTH] {
            assert!(manager.remove_recipe(id));
            assert!(!manager.remove_recipe(id));
        }
        assert!(manager.take_changed());
        assert!(!manager.take_changed());
        assert_eq!(smelt(&Item::BEEF), None);
        assert!(!brew());
        let smoking = CookingRecipeKind::Smoking;
        let beef = ItemStack::new(1, &Item::BEEF);
        assert!(Cooking::find_in(&manager.recipes(), &beef, smoking).is_some());

        manager.add_recipe(smelting(CHARCOAL, "minecraft:oak_log", "minecraft:diamond"));
        manager.add_recipe(smelting(CHARCOAL, "minecraft:oak_log", "minecraft:emerald"));
        assert_eq!(smelt(&Item::OAK_LOG), Some(&Item::EMERALD));
        assert_eq!(smelt(&Item::BIRCH_LOG), None);

        // Another type with the same id is only a second recipe if it is added.
        let torch = recipe("a:torch", "minecraft:stick", "minecraft:torch");
        manager.add_recipe(DynamicRecipe::Cooking(OwnedCookingRecipeType::Smelting(
            torch.clone(),
        )));
        let torch = DynamicRecipe::Cooking(OwnedCookingRecipeType::Blasting(torch));
        manager.add_recipe(torch.clone());
        assert_eq!(smelt(&Item::STICK), Some(&Item::TORCH));
        manager.replace_recipe(torch);
        assert_eq!(smelt(&Item::STICK), None);
        assert!(manager.remove_recipe("a:torch"));

        manager.set_recipes(
            vec![
                smelting(STEAK, "minecraft:beef", "minecraft:leather"),
                smelting(CHARCOAL, "minecraft:oak_log", "minecraft:stick"),
                smelting(GLASS, "minecraft:sand", "minecraft:brick"),
            ],
            [STEAK, CHARCOAL, GLASS].map(str::to_owned).into(),
        );
        assert_eq!(smelt(&Item::BEEF), None);
        assert_eq!(smelt(&Item::OAK_LOG), Some(&Item::EMERALD));
        assert_eq!(smelt(&Item::SAND), Some(&Item::BRICK));
        assert!(!brew());

        // Without the pack, only what the plugins did is left.
        manager.set_recipes(Vec::new(), HashSet::new());
        assert_eq!(smelt(&Item::BEEF), None);
        assert_eq!(smelt(&Item::OAK_LOG), Some(&Item::EMERALD));
        assert_eq!(smelt(&Item::SAND), Some(&Item::GLASS));
    }

    #[test]
    fn menus_do_not_make_removed_recipes() {
        let manager = Arc::new(RecipeManager::new());
        let crafts_planks = || {
            let grid = CraftingInventory::new(2, 2);
            grid.set_stack(0, ItemStack::new(1, &Item::OAK_LOG));
            match_crafting_recipe(&grid, Some(&*manager)).is_some()
        };
        let cuts_slabs = || {
            let stone = ItemStack::new(1, &Item::STONE);
            get_stonecutter_recipes(&stone, Some(&*manager))
                .iter()
                .flatten()
                .any(|choice| choice.result_id == "minecraft:stone_slab")
        };
        let upgrades_swords = || {
            let equipment = Arc::new(PublishedMutex::new(EntityEquipment::new()));
            let player = PlayerInventory::new(equipment, Arc::default());
            let menu = SmithingTableScreenHandler::new(1, &Arc::new(player), Some(manager.clone()));
            let inputs = [
                &Item::NETHERITE_UPGRADE_SMITHING_TEMPLATE,
                &Item::DIAMOND_SWORD,
                &Item::NETHERITE_INGOT,
            ];
            for (slot, item) in inputs.into_iter().enumerate() {
                menu.input_inventory
                    .set_stack(slot, ItemStack::new(1, item));
            }
            menu.update_output();
            menu.recipe_used().is_some()
        };
        assert!(crafts_planks() && cuts_slabs() && upgrades_swords());

        for id in [
            "minecraft:oak_planks",
            "minecraft:stone_slab_from_stone_stonecutting",
            "minecraft:netherite_sword_smithing",
        ] {
            assert!(manager.remove_recipe(id), "{id}");
        }
        assert!(!crafts_planks() && !cuts_slabs() && !upgrades_swords());
    }

    #[test]
    fn cooks_added_recipes_of_the_right_kind() {
        let recipes = RecipeManager::new();
        for added in [
            OwnedCookingRecipeType::Smoking(recipe("a:smoke", "minecraft:stick", "stone")),
            OwnedCookingRecipeType::Smelting(recipe(
                "a:smelt",
                "minecraft:stick",
                "minecraft:coal",
            )),
            OwnedCookingRecipeType::Smelting(recipe("a:none", "minecraft:apple", "a:gone")),
        ] {
            recipes.add_recipe(DynamicRecipe::Cooking(added));
        }

        let recipes = recipes.recipes();
        let find = |item, kind| Cooking::find_in(&recipes, &ItemStack::new(1, item), kind);
        let smelting = find(&Item::STICK, CookingRecipeKind::Smelting).unwrap();
        assert_eq!((smelting.id(), smelting.time()), ("a:smelt", 50));
        let result = smelting.result();
        assert_eq!((result.item, result.item_count), (&Item::COAL, 2));
        assert_eq!(cooking_experience(&recipes, "a:smelt"), Some(1.5));

        assert!(find(&Item::STICK, CookingRecipeKind::Blasting).is_none());
        assert!(find(&Item::COAL, CookingRecipeKind::Smelting).is_none());
        let unknown = find(&Item::APPLE, CookingRecipeKind::Smelting).unwrap();
        assert!(unknown.result().is_empty());
    }
}
