//! Runs `own_event_fixture` of `puffkin-plugin-api` on the real host.
//!
//! The fixture is compiled for `wasm32-wasip3`, so the first run needs
//! `rustup target add wasm32-wasip3`

// The Android emulator job has no cargo to build the fixture with
#![cfg(not(target_os = "android"))]

mod fixture;

use std::{error::Error, sync::Arc};

use puffkin_core::{
    block::entities::furnace::FurnaceBlockEntity, content::Content, entity::EntityBase,
};
use puffkin_data::{Block, block_properties::FurnaceLikeProperties, dimension::Dimension};
use puffkin_test_support::{HANG_TIMEOUT, java_sound_recipient, server_with, wait_until};
use puffkin_util::math::position::BlockPos;
use puffkin_wasm_host::WasmPluginLoader;
use puffkin_world::{chunk::ChunkData, world::BlockFlags};
use tokio::time::timeout;

const POS: BlockPos = BlockPos::new(0, 64, 0);

#[tokio::test(flavor = "multi_thread")]
async fn plugins_can_cause_the_events_they_listen_to() -> Result<(), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    // The host caches compiled plugins next to them, and other tests run at the same time.
    let path = folder.path().join("fixture.wasm");
    fixture::build("own_event_fixture", &path)?;
    let server = server_with(&folder, Content::EMPTY, |_| ()).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let (player, _peer) = java_sound_recipient(&server, &world, "Alex")?;
    let manager = &server.plugin_manager;
    let loader = Arc::new(WasmPluginLoader::new(fixture::LINKS));
    manager.add_loader(&server, loader).await;
    let plugin = manager.try_load_plugin(&server, &path).await?;
    let ask = async |action: &str| -> Result<String, Box<dyn Error>> {
        let answer = manager.send_message("test", &plugin.name, action.as_bytes());
        let answer = timeout(HANG_TIMEOUT, answer)
            .await
            .map_err(|_| "the plugin hangs")?;
        Ok(String::from_utf8(
            answer.map_err(|()| "the plugin is gone")??,
        )?)
    };

    assert_eq!(ask("player").await?, "effect, effect");
    assert_eq!(ask("stand").await?, "effect");

    // The plugin does not await these, so its handlers run after the call.
    ask("velocity").await?;
    wait_until(HANG_TIMEOUT, || {
        player.get_entity().velocity.load().y == 2.0
    })
    .await?;
    assert_eq!(ask("events").await?, "velocity");
    ask("plain").await?;
    wait_until(HANG_TIMEOUT, || player.sleeping_since.load().is_some()).await?;
    assert_eq!(
        ask("events").await?,
        "knockback, sign, links, statistic, pose, velocity"
    );

    // This changes the block at once, so the plugin misses its own event.
    let chunk = ChunkData::empty_sync(0, 0);
    (world.level.loaded_chunks).insert(POS.chunk_position(), chunk);
    let furnace = Block::FURNACE.default_state.id;
    world.set_block_state(&POS, furnace, BlockFlags::empty());
    world.add_block_entity(Arc::new(FurnaceBlockEntity::new(POS)));
    assert_eq!(ask("furnace").await?, "");
    let state = world.get_block_state_id(&POS);
    assert_eq!(state.to_block(), &Block::FURNACE);
    assert!(FurnaceLikeProperties::from_state_id(state).lit);

    server.stop();
    server.shutdown().await;
    Ok(())
}
