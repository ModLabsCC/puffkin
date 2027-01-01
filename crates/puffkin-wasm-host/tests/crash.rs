//! Runs `crash_fixture` of `puffkin-plugin-api` on the real host.
//!
//! The fixture is compiled for `wasm32-wasip3`, so the first run needs
//! `rustup target add wasm32-wasip3`

// The Android emulator job has no cargo to build the fixture with
#![cfg(not(target_os = "android"))]

mod fixture;

use std::{
    error::Error,
    sync::{Arc, PoisonError},
};

use puffkin_core::{content::Content, entity::player::Player, plugin::api::gui::menu_id};
use puffkin_data::{dimension::Dimension, packet::CURRENT_MC_VERSION};
use puffkin_protocol::{
    java::{client::play::CSystemChatMessage, packet_decoder::TCPNetworkDecoder},
    packet::MultiVersionJavaPacket,
};
use puffkin_test_support::{HANG_TIMEOUT, java_sound_recipient, server_with, wait_until};
use puffkin_util::PermissionLvl;
use puffkin_wasm_host::WasmPluginLoader;
use tokio::{io::BufReader, time::timeout};

/// The menu of a plugin that the player sees.
fn menu_of(player: &Player) -> Option<u64> {
    let screen = player
        .current_screen_handler
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    menu_id(&*screen.lock().unwrap_or_else(PoisonError::into_inner))
}

#[tokio::test(flavor = "multi_thread")]
async fn plugins_start_again_after_a_crash_but_not_over_and_over() -> Result<(), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    // The host caches compiled plugins next to them, and other tests run at the same time.
    let path = folder.path().join("fixture.wasm");
    fixture::build("crash_fixture", &path)?;
    let server = server_with(&folder, Content::EMPTY, |_| ()).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let (player, peer) = java_sound_recipient(&server, &world, "Alex")?;
    player.permission_lvl.store(PermissionLvl::Four);
    let mut received = TCPNetworkDecoder::new(BufReader::new(peer));
    let manager = &server.plugin_manager;
    let loader = Arc::new(WasmPluginLoader::new(fixture::LINKS));
    manager.add_loader(&server, loader).await;
    let plugin = manager.try_load_plugin(&server, &path).await?;
    let first_menu = menu_of(&player).ok_or("the plugin opened no menu")?;
    player.tick();
    assert_eq!(menu_of(&player), Some(first_menu));

    let crash = manager.send_message("test", &plugin.name, b"crash");
    assert!(!matches!(crash.await, Ok(Ok(_))));
    // It starts again, and opens its menu for those who are online
    wait_until(HANG_TIMEOUT, || {
        menu_of(&player).is_some_and(|menu| menu != first_menu)
    })
    .await?;
    wait_until(HANG_TIMEOUT, || manager.is_plugin_active(&plugin.name)).await?;

    let crash = manager.send_message("test", &plugin.name, b"crash");
    assert!(!matches!(crash.await, Ok(Ok(_))));
    wait_until(HANG_TIMEOUT, || !manager.is_plugin_loaded(&plugin.name)).await?;
    let mut messages = Vec::new();
    while messages.len() < 2 {
        let packet = timeout(HANG_TIMEOUT, received.get_raw_packet()).await??;
        if packet.id == CSystemChatMessage::to_id(CURRENT_MC_VERSION) {
            messages.push(String::from_utf8_lossy(&packet.payload).into_owned());
        }
    }
    assert!(messages[0].contains("was started again"), "{messages:?}");
    assert!(messages[1].contains("stays off"), "{messages:?}");
    player.tick();
    assert_eq!(menu_of(&player), None);

    server.stop();
    server.shutdown().await;
    Ok(())
}
