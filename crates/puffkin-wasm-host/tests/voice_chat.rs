//! Runs `voice_chat_fixture` of `puffkin-plugin-api` on the real host.
//!
//! The fixture is compiled for `wasm32-wasip3`, so the first run needs
//! `rustup target add wasm32-wasip3`

// The Android emulator job has no cargo to build the fixture with
#![cfg(not(target_os = "android"))]

mod fixture;

use std::{error::Error, net::SocketAddr, sync::Arc};

use puffkin_core::{
    content::Content,
    net::voice_chat::VoiceChat,
    plugin::events::player::{PlayerVoiceChatEvent, VoiceChatChange},
};
use puffkin_data::dimension::Dimension;
use puffkin_test_support::{java_sound_recipient, server_with};
use puffkin_wasm_host::WasmPluginLoader;

#[tokio::test(flavor = "multi_thread")]
async fn plugins_use_the_voice_chat_until_they_unload() -> Result<(), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    // The host caches compiled plugins next to them, and other tests run at the same time.
    let path = folder.path().join("fixture.wasm");
    fixture::build("voice_chat_fixture", &path)?;
    let server = server_with(&folder, Content::EMPTY, |_| ()).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let (player, _peer) = java_sound_recipient(&server, &world, "Alex")?;
    let manager = &server.plugin_manager;
    let loader = Arc::new(WasmPluginLoader::new(fixture::LINKS));
    manager.add_loader(&server, loader).await;
    let plugin = manager.try_load_plugin(&server, &path).await?;
    let ask = async |action: &str| -> Result<String, Box<dyn Error>> {
        let answer = manager.send_message("test", &plugin.name, action.as_bytes());
        let answer = answer.await.map_err(|()| "the plugin is gone")??;
        Ok(String::from_utf8(answer)?)
    };

    assert_eq!(ask("mute").await?, "[] muted: false, connected: false");
    assert_eq!(ask("add").await?, "[] muted: false, connected: false");

    VoiceChat::start(&server, SocketAddr::from(([127, 0, 0, 1], 0)));
    let voice_chat = server.voice_chat.get().ok_or("the voice chat is off")?;
    voice_chat.player_joined(&player);
    assert_eq!(
        ask("add").await?,
        "[\"Alex\"] muted: false, connected: false"
    );
    assert_eq!(ask("close").await?, "[] muted: false, connected: false");
    assert_eq!(ask("remove").await?, "false");
    assert_eq!(
        ask("listen").await?,
        "[\"Alex\"] muted: false, connected: false"
    );
    assert_eq!(ask("remove").await?, "true");
    assert_eq!(ask("team").await?, "Alex true");

    let id = player.gameprofile.id;
    voice_chat.set_muted("another", id, true);
    assert_eq!(ask("unmute").await?, "[] muted: true, connected: false");
    voice_chat.set_muted("another", id, false);
    assert_eq!(ask("mute").await?, "[] muted: true, connected: false");

    for change in [
        VoiceChatChange::Connected,
        VoiceChatChange::StartedSpeaking,
        VoiceChatChange::StoppedSpeaking,
        VoiceChatChange::Disconnected,
    ] {
        let player = player.clone();
        let event = PlayerVoiceChatEvent { player, change };
        manager.fire(&server, event).await;
    }
    assert_eq!(
        ask("events").await?,
        "Alex connected, Alex started, Alex stopped, Alex disconnected"
    );

    assert!(voice_chat.is_muted(id));
    manager.unload_loaded(&plugin).await?;
    assert!(!voice_chat.is_muted(id));
    server.stop();
    server.shutdown().await;
    Ok(())
}
