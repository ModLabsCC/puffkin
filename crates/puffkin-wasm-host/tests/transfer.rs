//! Runs `transfer_fixture` of `puffkin-plugin-api` on the real host.
//!
//! The fixture is compiled for `wasm32-wasip3`, so the first run needs
//! `rustup target add wasm32-wasip3`

// The Android emulator job has no cargo to build the fixture with
#![cfg(not(target_os = "android"))]

mod fixture;

use std::{error::Error, sync::Arc, time::Duration};

use puffkin_core::{
    content::Content,
    entity::player::{TransferArrival, TransferWay},
    plugin::events::player::{PlayerTransferArriveEvent, PlayerTransferReadyEvent},
};
use puffkin_data::{dimension::Dimension, packet::CURRENT_MC_VERSION};
use puffkin_protocol::{
    java::{
        client::play::{CSoundEffect, CTitleAnimation, CTitleText, CTransfer},
        packet_decoder::TCPNetworkDecoder,
    },
    packet::MultiVersionJavaPacket,
};
use puffkin_test_support::{java_sound_recipient, server_with};
use puffkin_wasm_host::WasmPluginLoader;
use tokio::{
    io::BufReader,
    time::{Instant, timeout},
};

const TICK: Duration = Duration::from_millis(50);
const PACKET_LIMIT: Duration = Duration::from_secs(10);

#[tokio::test(flavor = "multi_thread")]
async fn a_plugin_covers_the_way_to_another_server() -> Result<(), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    // The host caches compiled plugins next to them, and other tests run at the same time.
    let path = folder.path().join("fixture.wasm");
    fixture::build("transfer_fixture", &path)?;
    let server = server_with(&folder, Content::EMPTY, |_| ()).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let (player, peer) = java_sound_recipient(&server, &world, "Alex")?;
    let mut decoder = TCPNetworkDecoder::new(BufReader::new(peer));
    let version = CURRENT_MC_VERSION;
    let mut expect = async |expected: &[i32]| -> Result<(), Box<dyn Error>> {
        for expected in expected {
            let packet = async {
                while decoder.get_raw_packet().await?.id != *expected {}
                Ok::<_, Box<dyn Error>>(())
            };
            timeout(PACKET_LIMIT, packet).await??;
        }
        Ok(())
    };
    let covered = [
        CTitleAnimation::to_id(version),
        CTitleText::to_id(version),
        CSoundEffect::to_id(version),
    ];
    let manager = &server.plugin_manager;
    let loader = Arc::new(WasmPluginLoader::new(fixture::LINKS));
    manager.add_loader(&server, loader).await;
    let plugin = manager.try_load_plugin(&server, &path).await?;
    let ticking = server.clone();
    let ticks = tokio::spawn(async move {
        loop {
            ticking.tick();
            ticking.update_tick_times(0);
            tokio::time::sleep(TICK).await;
        }
    });

    let leave = async |data: &str| {
        let (host, way) = ("game.example".to_owned(), TransferWay::SameWorld);
        let data = data.as_bytes().to_vec();
        let event = PlayerTransferReadyEvent::new(player.clone(), host, 25565, way, data);
        manager.fire(&server, event).await
    };
    let since = Instant::now();
    let departure = leave("from the lobby").await;
    assert!(since.elapsed() >= Duration::from_millis(400));
    assert!(!departure.cancelled);
    assert_eq!(departure.data, b"from the lobby black");
    expect(&covered).await?;
    assert!(leave("stay").await.cancelled);

    let arrival = TransferArrival {
        way: TransferWay::SameWorld,
        data: departure.data,
        came_back: false,
    };
    let player = player.clone();
    let event = PlayerTransferArriveEvent { player, arrival };
    manager.fire(&server, event).await;
    expect(&covered).await?;

    // This server has no seamless transfers
    let sent = manager.send_message("test", &plugin.name, b"127.0.0.1");
    let sent = sent.await.map_err(|()| "the plugin is gone")??;
    assert_eq!(String::from_utf8(sent)?, "TransferWay::NewConnection false");
    expect(&[CTransfer::to_id(version)]).await?;

    ticks.abort();
    server.stop();
    server.shutdown().await;
    Ok(())
}
