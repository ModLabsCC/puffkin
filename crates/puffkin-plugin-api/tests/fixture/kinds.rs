//! A container of this plugin, which melts two things into a third one

use std::sync::atomic::{AtomicBool, Ordering};

use puffkin_plugin_api::{
    ContainerKind, ContainerRecipe, ContainerSlot, EntityType, PersistentDataHolder,
    PlacedContainer, RecipeInput, Result, Screen, Server, Sides, World,
    container::{self, ContainerOutput, ContainerWork},
    item_stack::ItemStack,
};

use crate::{POS, describe, named, remember};

const NAME: &str = "fixture:crucible";

static IS_HOT: AtomicBool = AtomicBool::new(false);

fn bronze() -> ContainerRecipe {
    ContainerRecipe::new("bronze", 200)
        .input(RecipeInput::new("copper_ingot").with_count(3))
        .input("iron_ingot")
        .output(ItemStack::new("minecraft:gold_ingot", 4))
}

fn crucible() -> ContainerKind {
    ContainerKind::new(NAME, "Crucible", Screen::Furnace)
        .slot(0, ContainerSlot::input())
        .slot(
            1,
            ContainerSlot::input()
                .only(["minecraft:iron_ingot", "#minecraft:coals"])
                .max(8)
                .insert(Sides::around()),
        )
        .slot(2, ContainerSlot::output())
}

async fn register() -> Result<()> {
    crucible()
        .recipe(bronze())
        .works_while(async |_| IS_HOT.load(Ordering::Relaxed))
        .on_start(async |_, start| {
            remember(format!("start {} {}", start.recipe, start.time));
            start.set_time(3);
        })
        .on_done(async |crucible, mut done| {
            let made = crucible.get_int("fixture", "made").await.unwrap_or(0) + 1;
            crucible.set_int("fixture", "made", made).await;
            let outputs = std::mem::take(&mut done.outputs).into_iter();
            let outputs: Vec<_> = outputs.map(|output| Some(output.item)).collect();
            remember(format!(
                "done {}: {}",
                done.recipe,
                describe(&outputs).await
            ));
            let sticks = |count| ContainerOutput::new(ItemStack::new("minecraft:stick", count));
            if let Err(error) = done.set_outputs([65].map(sticks)) {
                remember(error);
            }
            if let Err(error) = done.set_outputs([64, 1].map(sticks)) {
                remember(error);
            }
            let made_here = named("minecraft:gold_ingot", 5).await;
            if let Err(error) = done.set_outputs([ContainerOutput::new(made_here)]) {
                remember(error);
            }
        })
        .on_change(async |_, changes| {
            let by = changes
                .player
                .map_or("nobody".to_owned(), |player| player.get_name());
            for change in changes.changes {
                let before = describe(&[change.before]).await;
                let after = describe(&[change.after]).await;
                remember(format!("{by} changed {}: {before} -> {after}", change.slot));
            }
        })
        .on_open(async |crucible, player| {
            let viewers = crucible.get_viewers().len();
            remember(format!("{} opened, {viewers} there", player.get_name()));
        })
        .on_close(async |crucible, player| {
            let viewers = crucible.get_viewers().len();
            remember(format!("{} closed, {viewers} there", player.get_name()));
        })
        .register()
        .await
}

async fn mistakes(world: &World) -> String {
    let item = || ItemStack::new("minecraft:gold_ingot", 1);
    let recipe = || ContainerRecipe::new("wrong", 1).input("iron_ingot");
    let kind = |name| ContainerKind::new(name, "", Screen::Hopper);
    let results = [
        kind("Crucible").register().await,
        ContainerKind::new("fixture:a", "", Screen::Merchant)
            .register()
            .await,
        kind("fixture:a")
            .slot(5, ContainerSlot::input())
            .register()
            .await,
        kind("fixture:a")
            .slot(0, ContainerSlot::input().only(["ore"]))
            .register()
            .await,
        crucible()
            .recipe(recipe())
            .recipe(recipe())
            .register()
            .await,
        crucible().recipe(recipe().input("ore")).register().await,
        crucible()
            .recipe(recipe().input_from(2, "coal"))
            .register()
            .await,
        crucible()
            .recipe(recipe().output_to(0, item()))
            .register()
            .await,
        crucible()
            .recipe(recipe().output(item()).output(ItemStack::new("stick", 1)))
            .register()
            .await,
        crucible().fuel("ore", 1).register().await,
        container::place(world, POS, "fixture:a").map(|_| ()),
    ];
    let errors = results.map(|result| result.err().unwrap_or_default());
    errors.join("\n")
}

async fn fill(crucible: &PlacedContainer) -> String {
    let items = crucible.get_inventory();
    // The slots of a furnace hold a stack each, but one of these only 8.
    let dirt = [64, 64, 9].map(|count| ItemStack::new("minecraft:dirt", count));
    let left = items.add_items(dirt.into()).await;
    let left: Vec<_> = left.into_iter().map(Some).collect();
    let left = describe(&left).await;
    items.clear().await;
    let iron = ItemStack::new("minecraft:iron_ingot", 2);
    items.set_item(1, Some(iron)).await;
    items
        .set_item(0, Some(named("minecraft:copper_ingot", 5).await))
        .await;
    let before = crucible.get_work();
    crucible.set_work(&ContainerWork {
        recipe: Some("bronze".into()),
        spent: 1,
        total: 3,
        burn_left: 0,
        burn_total: 0,
    });
    let made = crucible.get_int("fixture", "made").await;
    let y = crucible.position().map_or(0, |(_, position)| position.y);
    let kind = crucible.kind();
    format!("{kind} at {y}, made {made:?}, {left} left\n{before:?}")
}

/// Puts one on an entity and on the player, and takes it off again.
async fn on_entities(server: &Server, world: &World) -> Result<String> {
    let entity = world
        .spawn_entity(EntityType::Interaction, (8.5, 70.0, 8.5))
        .await;
    let placed = container::place_on(&entity, NAME)?;
    let iron = ItemStack::new("minecraft:iron_ingot", 2);
    placed.get_inventory().set_item(1, Some(iron)).await;
    let found = container::get_on(&entity).ok_or("there is no container")?;
    let has_block = found.position().is_some();
    let is_same = found.get_entity().map(|on| on.get_id()) == Some(entity.get_id());
    let items = found.get_inventory().get_all_items();
    let items = describe(&items).await;
    let removed = found.remove(true).await && container::get_on(&entity).is_none();
    let player = server.get_all_players().remove(0).as_entity();
    let error = container::place_on(&player, NAME).err().unwrap_or_default();
    Ok(format!("{is_same} {has_block} {removed}, {items}\n{error}"))
}

pub async fn handle(step: &[u8], server: &Server, world: &World) -> Result<String> {
    let placed = || container::get(world, POS).ok_or("there is no container");
    Ok(match step {
        b"register" => {
            register().await?;
            String::new()
        }
        b"unregister" => {
            container::unregister(NAME);
            String::new()
        }
        b"mistakes" => mistakes(world).await,
        b"place" => container::place(world, POS, NAME)?.kind(),
        b"heat" => {
            IS_HOT.store(true, Ordering::Relaxed);
            String::new()
        }
        b"fill" => fill(&placed()?).await,
        b"open" => {
            let player = server.get_all_players().remove(0);
            placed()?.open(&player).await.to_string()
        }
        b"entity" => on_entities(server, world).await?,
        b"remove" => {
            let placed = placed()?;
            let removed = [placed.remove(true).await, placed.remove(true).await];
            format!("{removed:?} {}", placed.is_removed())
        }
        _ => return Err("there is no such step".into()),
    })
}
