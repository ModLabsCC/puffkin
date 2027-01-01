//! Runs `server_list_fixture` of `puffkin-plugin-api` on the real host.
//!
//! The fixture is compiled for `wasm32-wasip3`, so the first run needs
//! `rustup target add wasm32-wasip3`

// The Android emulator job has no cargo to build the fixture with
#![cfg(not(target_os = "android"))]

mod fixture;

use std::{
    error::Error,
    sync::{Arc, atomic::Ordering},
};

use puffkin_core::{
    content::Content,
    net::{PacketRateLimiter, java::pending::PendingConnection},
    server::Server,
};
use puffkin_data::dimension::Dimension;
use puffkin_protocol::{java::packet_decoder::TCPNetworkDecoder, ser::NetworkReadSliceExt};
use puffkin_test_support::{HANG_TIMEOUT, java_player, server_with};
use puffkin_wasm_host::WasmPluginLoader;
use serde_json::{Value, json};
use tokio::time::timeout;
use uuid::Uuid;

/// What the server list shows about the players.
async fn ping(server: &Arc<Server>) -> Result<Value, Box<dyn Error>> {
    let (transport, peer) = tokio::io::duplex(1 << 16);
    let (read, write) = tokio::io::split(transport);
    let mut connection = PendingConnection::from_transport(
        Box::new(read),
        Box::new(write),
        "127.0.0.1:25565".parse()?,
        0,
        PacketRateLimiter::new(false, 0.0, 0.0),
        Arc::downgrade(server),
    );
    connection.handle_status_request(server).await;
    let mut client = TCPNetworkDecoder::new(peer);
    let answer = timeout(HANG_TIMEOUT, client.get_raw_packet()).await??;
    let answer = (&mut &answer.payload[..]).get_str_borrowed()?;
    Ok(serde_json::from_str::<Value>(answer)?["players"].take())
}

#[tokio::test(flavor = "multi_thread")]
async fn plugins_choose_the_names_in_the_server_list() -> Result<(), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    // The host caches compiled plugins next to them, and other tests run at the same time.
    let path = folder.path().join("fixture.wasm");
    fixture::build("server_list_fixture", &path)?;
    let server = server_with(&folder, Content::EMPTY, |_| ()).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    for (id, name) in [(1, "Alex"), (2, "Steve")] {
        let (player, _peer) = java_player(&server, &world, Uuid::from_u128(id), name)?;
        let status = server.get_status();
        let mut status = status.lock().map_err(|error| error.to_string())?;
        status.add_player(&player, true);
    }
    let alex = json!({ "name": "Alex", "id": "00000000-0000-0000-0000-000000000001" });
    let steve = json!({ "name": "Steve", "id": "00000000-0000-0000-0000-000000000002" });
    let friends = json!({ "name": "and friends", "id": "00000000-0000-0000-0000-000000000000" });
    let shown = ping(&server).await?;
    assert_eq!(shown["online"], 2);
    assert_eq!(shown["sample"], json!([alex, steve]));

    let manager = &server.plugin_manager;
    let loader = Arc::new(WasmPluginLoader::new(fixture::LINKS));
    manager.add_loader(&server, loader).await;
    manager.try_load_plugin(&server, &path).await?;
    let shown = ping(&server).await?;
    assert_eq!(shown["online"], 1);
    assert_eq!(shown["sample"], json!([steve, friends]));

    // The plugin does not get the names that the server hides
    let settings = &server.management_hub.settings;
    settings.hide_online_players.store(true, Ordering::Relaxed);
    assert_eq!(ping(&server).await?["sample"], json!([friends]));

    server.stop();
    server.shutdown().await;
    Ok(())
}
