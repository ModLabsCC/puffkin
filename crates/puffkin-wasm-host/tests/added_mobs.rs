//! Runs `added_mob_fixture` of `puffkin-plugin-api` on the real host.
//!
//! The fixture is compiled for `wasm32-wasip3`, so the first run needs
//! `rustup target add wasm32-wasip3`

// The Android emulator job has no cargo to build the fixture with
#![cfg(not(target_os = "android"))]

mod fixture;

use std::{error::Error, sync::Arc};

use puffkin_core::content::Content;
use puffkin_data::{
    custom_mob::{self, Definition},
    dimension::Dimension,
    entity::EntityType,
};
use puffkin_test_support::server_with;
use puffkin_util::translation::Locale;
use puffkin_wasm_host::WasmPluginLoader;

#[tokio::test(flavor = "multi_thread")]
async fn plugins_spawn_mobs_of_data_packs_by_their_name() -> Result<(), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    // The host caches compiled plugins next to them, and other tests run at the same time.
    let path = folder.path().join("fixture.wasm");
    fixture::build("added_mob_fixture", &path)?;
    let golem = custom_mob::add("fixture:golem", Definition::of(&EntityType::IRON_GOLEM))?;
    let server = server_with(&folder, Content::EMPTY, |_| ()).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let manager = &server.plugin_manager;
    let loader = Arc::new(WasmPluginLoader::new(fixture::LINKS));
    manager.add_loader(&server, loader).await;
    manager.try_load_plugin(&server, &path).await?;

    let entities = world.entities.load();
    let golems = entities.iter().filter(|entity| {
        let entity = entity.get_entity();
        entity.entity_type.is_exactly(golem)
    });
    let names = golems.map(|golem| {
        let name = golem.get_entity().custom_name.load();
        (**name).as_ref().map(|name| name.0.get_text(Locale::EnUs))
    });
    let mut names: Vec<_> = names.collect();
    names.sort_unstable();
    assert_eq!(names, [None, Some("Rocky".to_owned())]);
    server.stop();
    server.shutdown().await;
    Ok(())
}
