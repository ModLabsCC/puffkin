//! Runs `placeholder_fixture` of `puffkin-plugin-api` on the real host.
//!
//! The fixture is compiled for `wasm32-wasip3`, so the first run needs
//! `rustup target add wasm32-wasip3`

// The Android emulator job has no cargo to build the fixture with
#![cfg(not(target_os = "android"))]

mod fixture;

use std::{error::Error, sync::Arc};

use puffkin_core::{content::Content, placeholder::fill_blocking};
use puffkin_data::dimension::Dimension;
use puffkin_test_support::{java_sound_recipient, server_with};
use puffkin_util::text::TextComponent;
use puffkin_wasm_host::WasmPluginLoader;

#[tokio::test(flavor = "multi_thread")]
async fn plugins_have_placeholders_until_they_unload() -> Result<(), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    // The host caches compiled plugins next to them, and other tests run at the same time.
    let path = folder.path().join("fixture.wasm");
    std::fs::copy(fixture::build("placeholder_fixture")?, &path)?;
    let server = server_with(&folder, Content::EMPTY, |_| ()).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let (player, _peer) = java_sound_recipient(&server, &world, "Alex")?;
    let manager = &server.plugin_manager;
    let loader = Arc::new(WasmPluginLoader::new(fixture::LINKS));
    manager.add_loader(&server, loader).await;
    let plugin = manager.try_load_plugin(&server, &path).await?;

    let text = "%fixture_echo_a_b% %fixture_own% %fixture_echo% %fixture_removed%";
    let filled = manager.send_message("test", &plugin.name, text.as_bytes());
    let filled = filled.await.map_err(|()| "the plugin is gone")??;
    assert_eq!(
        String::from_utf8(filled)?,
        "nobody:a_b [nobody:own] %fixture_echo% %fixture_removed%"
    );

    let shown = || {
        let text = TextComponent::text(text);
        fill_blocking(&server, Some(&player), text).get_text()
    };
    assert_eq!(
        shown(),
        "Alex:a_b [Alex:own] %fixture_echo% %fixture_removed%"
    );

    manager.unload_loaded(&plugin).await?;
    assert_eq!(shown(), text);
    server.stop();
    server.shutdown().await;
    Ok(())
}
