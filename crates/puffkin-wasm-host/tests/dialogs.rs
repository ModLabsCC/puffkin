//! Runs `dialog_fixture` of `puffkin-plugin-api` on the real host.
//!
//! The fixture is compiled for `wasm32-wasip3`, so the first run needs
//! `rustup target add wasm32-wasip3`

// The Android emulator job has no cargo to build the fixture with
#![cfg(not(target_os = "android"))]

mod fixture;

use std::{error::Error, sync::Arc};

use puffkin_core::{
    content::Content, data::datapack::dynamic_registry_manager::DIALOGS,
    plugin::player::player_join::PlayerJoinEvent,
};
use puffkin_data::dimension::Dimension;
use puffkin_nbt::{Nbt, deserializer::NbtReadHelperJava};
use puffkin_test_support::{java_sound_recipient, server_with};
use puffkin_util::text::TextComponent;
use puffkin_wasm_host::WasmPluginLoader;

#[tokio::test(flavor = "multi_thread")]
async fn plugins_put_their_dialogs_on_the_key() -> Result<(), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    // The host caches compiled plugins next to them, and other tests run at the same time.
    let path = folder.path().join("fixture.wasm");
    fixture::build("dialog_fixture", &path)?;
    let server = server_with(&folder, Content::EMPTY, |_| ()).await?;
    let manager = &server.plugin_manager;
    let loader = Arc::new(WasmPluginLoader::new(fixture::LINKS));
    manager.add_loader(&server, loader).await;
    manager.try_load_plugin(&server, &path).await?;

    let registries = &server.datapack_manager;
    let menu = registries.get_dynamic_registry_entry_data(DIALOGS, "fixture:menu");
    let menu = menu.ok_or("the dialog is not registered")?;
    let mut menu = std::io::Cursor::new(&menu[..]);
    let menu = Nbt::read_unnamed(&mut NbtReadHelperJava::new(&mut menu))?.root_tag;
    assert_eq!(menu.get_string("type"), Some("minecraft:multi_action"));
    assert!(format!("{menu:?}").contains("fixture:join/survival"));
    assert!(!registries.has_dynamic_registry_entry(DIALOGS, "minecraft:menu"));

    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let (player, _peer) = java_sound_recipient(&server, &world, "Alex")?;
    let join = PlayerJoinEvent::new(player, TextComponent::empty());
    let join = manager.fire(&server, join).await;
    assert_eq!(
        join.join_message.get_text(),
        r#"Ok(()) Err("there is no dialog fixture:gone")"#
    );
    server.stop();
    server.shutdown().await;
    Ok(())
}
