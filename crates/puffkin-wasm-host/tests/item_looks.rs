//! Runs `item_look_fixture` of `puffkin-plugin-api` on the real host.
//!
//! The fixture is compiled for `wasm32-wasip3`, so the first run needs
//! `rustup target add wasm32-wasip3`

// The Android emulator job has no cargo to build the fixture with
#![cfg(not(target_os = "android"))]

mod fixture;

use std::{error::Error, sync::Arc};

use puffkin_core::content::Content;
use puffkin_data::{
    data_component::DataComponent, dimension::Dimension, item::Item, item_look::ItemLook,
    item_stack::ItemStack,
};
use puffkin_test_support::{java_sound_recipient, server_with};
use puffkin_util::text::{
    TextComponent,
    color::{Color, NamedColor},
};
use puffkin_wasm_host::WasmPluginLoader;

#[tokio::test(flavor = "multi_thread")]
async fn plugins_change_how_items_look_until_they_unload() -> Result<(), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    // The host caches compiled plugins next to them, and other tests run at the same time.
    let path = folder.path().join("fixture.wasm");
    fixture::build("item_look_fixture", &path)?;
    let server = server_with(&folder, Content::EMPTY, |_| ()).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let (player, _peer) = java_sound_recipient(&server, &world, "Alex")?;
    let manager = &server.plugin_manager;
    let loader = Arc::new(WasmPluginLoader::new(fixture::LINKS));
    manager.add_loader(&server, loader).await;
    let plugin = manager.try_load_plugin(&server, &path).await?;

    let look = async |item: &'static Item, is_button| {
        let item = ItemStack::new(3, item);
        manager.item_look(&server, &player, &item, is_button).await
    };
    let sword = ItemLook {
        name: Some(TextComponent::text("Blade")),
        name_color: Some(Color::Named(NamedColor::Gold)),
        lore: vec![TextComponent::text("Seen by Alex")],
        replaces_lore: true,
        hidden: vec![DataComponent::AttributeModifiers],
        tooltip_style: Some("test:rare".into()),
    };
    assert_eq!(look(&Item::DIAMOND_SWORD, false).await, sword);
    assert_eq!(look(&Item::STONE, false).await, ItemLook::default());
    let button = ItemLook {
        name: Some(TextComponent::text("First")),
        lore: ["First", "Second"].map(TextComponent::text).into(),
        ..ItemLook::default()
    };
    assert_eq!(look(&Item::DIAMOND_SWORD, true).await, button);

    manager.unload_loaded(&plugin).await?;
    let gone = look(&Item::DIAMOND_SWORD, false).await;
    assert_eq!(gone, ItemLook::default());
    server.stop();
    server.shutdown().await;
    Ok(())
}
