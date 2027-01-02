//! Runs `path_fixture` of `puffkin-plugin-api` on the real host.
//!
//! The fixture is compiled for `wasm32-wasip3`, so the first run needs
//! `rustup target add wasm32-wasip3`

// The Android emulator job has no cargo to build the fixture with
#![cfg(not(target_os = "android"))]

mod fixture;

use std::{error::Error, sync::Arc};

use puffkin_core::content::Content;
use puffkin_data::{Block, dimension::Dimension};
use puffkin_test_support::server_with;
use puffkin_util::math::vector2::Vector2;
use puffkin_wasm_host::WasmPluginLoader;
use puffkin_world::chunk::ChunkData;

#[tokio::test(flavor = "multi_thread")]
async fn plugins_find_paths_around_walls() -> Result<(), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    // The host caches compiled plugins next to them, and other tests run at the same time.
    let path = folder.path().join("fixture.wasm");
    fixture::build("path_fixture", &path)?;
    let server = server_with(&folder, Content::EMPTY, |_| ()).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    // A floor with a wall from the west that ends at x 11.
    let chunk = ChunkData::empty_sync(0, 0);
    let stone = Block::STONE.default_state.id;
    for (x, z) in (0..16).flat_map(|x| (0..16).map(move |z| (x, z))) {
        chunk.set_block_absolute_y(x, 63, z, stone);
        if z == 5 && x < 12 {
            chunk.set_block_absolute_y(x, 64, z, stone);
            chunk.set_block_absolute_y(x, 65, z, stone);
        }
    }
    world.level.insert_loaded_chunk(Vector2::new(0, 0), chunk);

    let manager = &server.plugin_manager;
    let loader = Arc::new(WasmPluginLoader::new(fixture::LINKS));
    manager.add_loader(&server, loader).await;
    manager.try_load_plugin(&server, &path).await?;
    server.stop();
    server.shutdown().await;
    Ok(())
}
