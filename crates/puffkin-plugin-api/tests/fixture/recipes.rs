//! Reads, changes and removes recipes

use puffkin_plugin_api::{
    ItemStack,
    recipe::{
        CookingType, NeededComponents, Recipe, RecipeInput, RecipeKind, RecipeManager, ShapedInputs,
    },
};

use super::{describe, named};

/// Writes each recipe of the server back and returns those that failed
pub async fn write_back(recipes: &RecipeManager) -> String {
    let mut failed = Vec::new();
    for id in recipes.list_recipes() {
        let Some(recipe) = recipes.get_recipe(&id) else {
            failed.push(format!("{id} is gone"));
            continue;
        };
        if matches!(recipe.kind, RecipeKind::Special) {
            continue;
        }
        if let Err(error) = recipes.set_recipe(id.clone(), recipe).await {
            failed.push(format!("{id}: {error}"));
        }
    }
    failed.join("\n")
}

pub async fn change(recipes: &RecipeManager) -> Result<String, String> {
    let id = "iron_ingot_from_smelting_raw_iron";
    let mut iron = recipes.get_recipe(id).ok_or("no iron")?;
    if let RecipeKind::Cooking(cooking) = &mut iron.kind {
        cooking.time /= 2;
    }
    iron.output = Some(ItemStack::new("iron_ingot", 3));
    recipes.set_recipe(id.to_owned(), iron).await?;

    let coal = RecipeInput::new("#coals").with_count(4);
    let old = RecipeInput::new("stick").with_components_of(named("stick", 1).await);
    let crafting = Recipe::shaped(
        ["   ", " cs"],
        [('c', coal), ('s', old)],
        named("diamond", 2).await,
    );
    recipes
        .set_recipe("fixture:pressed".to_owned(), crafting)
        .await?;
    let read = recipes.get_recipe("fixture:pressed").ok_or("no diamond")?;
    let RecipeKind::Shaped(ShapedInputs { pattern, key }) = read.kind else {
        return Err("another kind of recipe".into());
    };
    let mut answer = vec![format!("{pattern:?}")];
    for (symbol, input) in key {
        let components = match input.components {
            Some(NeededComponents::AtLeast(stack)) => describe(&[Some(stack)]).await,
            Some(NeededComponents::Exactly(_)) => "exact".to_owned(),
            None => "any".to_owned(),
        };
        let RecipeInput { count, items, .. } = input;
        answer.push(format!("{symbol} = {count} {items:?} {components}"));
    }

    let removed = ["oak_planks", "minecraft:oak_planks", "fixture:nothing"];
    let removed = removed.map(|id| recipes.remove_recipe(id));
    answer.push(format!("removed {removed:?}"));
    Ok(answer.join("\n"))
}

/// Tries recipes that cannot work
pub async fn mistakes(recipes: &RecipeManager) -> String {
    let stick = || ItemStack::new("stick", 1);
    let dirt = || RecipeInput::new("dirt");
    let nothing: [RecipeInput; 0] = [];
    let mut errors = Vec::new();
    for recipe in [
        Recipe::stonecutting("no_such_item", stick()),
        Recipe::stonecutting(dirt().with_count(0), stick()),
        Recipe::stonecutting("dirt", ItemStack::new("diamond_sword", 2)),
        Recipe::shapeless(nothing, stick()),
        Recipe::shaped(["dd", "d"], [('d', dirt())], stick()),
        Recipe::shaped(["d?"], [('d', dirt())], stick()),
        Recipe::cooking(CookingType::Campfire, dirt().with_count(2), stick()),
        Recipe {
            output: None,
            ..Recipe::brewing("potion", "dirt", stick())
        },
        Recipe {
            kind: RecipeKind::Special,
            ..Recipe::stonecutting("dirt", stick())
        },
    ] {
        let result = recipes
            .set_recipe("fixture:mistake".to_owned(), recipe)
            .await;
        errors.push(result.err().unwrap_or_else(|| "it worked".to_owned()));
    }
    let named = Recipe::stonecutting("dirt", stick());
    let result = recipes.set_recipe("Not a name".to_owned(), named).await;
    errors.push(result.err().unwrap_or_else(|| "it worked".to_owned()));
    if recipes.get_recipe("fixture:mistake").is_some() {
        errors.push("a mistake was added".to_owned());
    }
    errors.join("\n")
}
