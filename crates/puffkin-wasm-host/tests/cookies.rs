//! Runs `cookie_fixture` of `puffkin-plugin-api` on the real host.
//!
//! The fixture is compiled for `wasm32-wasip3`, so the first run needs
//! `rustup target add wasm32-wasip3`

// The Android emulator job has no cargo to build the fixture with
#![cfg(not(target_os = "android"))]

mod fixture;

use std::{error::Error, sync::Arc};

use puffkin_core::{content::Content, plugin::player::player_login::PlayerLoginEvent};
use puffkin_data::{dimension::Dimension, packet::CURRENT_MC_VERSION};
use puffkin_protocol::{
    java::{
        client::play::{CPlayCookieRequest, CStoreCookie},
        packet_decoder::TCPNetworkDecoder,
        packet_encoder::TCPNetworkEncoder,
        server::play::SCookieResponse,
    },
    packet::MultiVersionJavaPacket,
};
use puffkin_test_support::{HANG_TIMEOUT, java_sound_recipient, server_with};
use puffkin_util::text::TextComponent;
use puffkin_wasm_host::WasmPluginLoader;
use tokio::{io::BufReader, time::timeout};

#[tokio::test(flavor = "multi_thread")]
async fn a_plugin_decides_by_a_cookie_who_may_join() -> Result<(), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    // The host caches compiled plugins next to them, and other tests run at the same time.
    let path = folder.path().join("fixture.wasm");
    fixture::build("cookie_fixture", &path)?;
    let server = server_with(&folder, Content::EMPTY, |_| ()).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let (player, peer) = java_sound_recipient(&server, &world, "Alex")?;
    let manager = &server.plugin_manager;
    let loader = Arc::new(WasmPluginLoader::new(fixture::LINKS));
    manager.add_loader(&server, loader).await;
    manager.try_load_plugin(&server, &path).await?;

    let reading = tokio::spawn({
        let (server, player) = (server.clone(), player.clone());
        async move {
            if let Some(client) = player.client.java() {
                client.progress_player_packets(&player, &server).await;
            }
        }
    });
    let (reader, writer) = tokio::io::split(peer);
    let mut decoder = TCPNetworkDecoder::new(BufReader::new(reader));
    let mut encoder = TCPNetworkEncoder::new(writer);
    let mut expect = async |expected: i32| -> Result<Vec<u8>, Box<dyn Error>> {
        loop {
            let packet = timeout(HANG_TIMEOUT, decoder.get_raw_packet()).await??;
            if packet.id == expected {
                return Ok(packet.payload.to_vec());
            }
        }
    };
    let client = player.client.java().ok_or("Expected Java client")?;
    for (ticket, refused) in [
        (None, Some("Not valid: None")),
        (
            Some(&b"used"[..]),
            Some("Not valid: Some([117, 115, 101, 100])"),
        ),
        (Some(b"valid"), None),
    ] {
        let login = PlayerLoginEvent::new(player.clone(), TextComponent::text("Full"));
        let game = async {
            let asked = expect(CPlayCookieRequest::to_id(CURRENT_MC_VERSION)).await?;
            assert_eq!(asked, b"\x0clobby:ticket");
            let (key, payload) = ("lobby:ticket", ticket);
            let answer = client.serialize_packet(&SCookieResponse { key, payload })?;
            encoder.write_packet(answer).await?;
            Ok::<_, Box<dyn Error>>(encoder.flush().await?)
        };
        let (login, answered) = tokio::join!(manager.fire(&server, login), game);
        answered?;
        assert_eq!(login.cancelled, refused.is_some());
        let message = login.kick_message.get_text();
        assert_eq!(message, refused.unwrap_or_default());
    }
    let stored = expect(CStoreCookie::to_id(CURRENT_MC_VERSION)).await?;
    assert_eq!(stored, b"\x0clobby:ticket\x04used");

    client.close();
    reading.await?;
    server.stop();
    server.shutdown().await;
    Ok(())
}
