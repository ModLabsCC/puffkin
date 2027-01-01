//! Runs `breaking_fixture` of `puffkin-plugin-api` on the real host.
//!
//! The fixture is compiled for `wasm32-wasip3`, so the first run needs
//! `rustup target add wasm32-wasip3`

// The Android emulator job has no cargo to build the fixture with
#![cfg(not(target_os = "android"))]

mod fixture;

use std::{error::Error, sync::Arc};

use puffkin_core::{content::Content, world::breaking_rules::Hardness};
use puffkin_data::{Block, dimension::Dimension, item::Item, item_stack::ItemStack};
use puffkin_test_support::{java_sound_recipient, server_with};
use puffkin_util::{Hand, math::position::BlockPos};
use puffkin_wasm_host::WasmPluginLoader;
use puffkin_world::{chunk::ChunkData, world::BlockFlags};

const MACHINE: BlockPos = BlockPos::new(8, 65, 10);

#[tokio::test(flavor = "multi_thread")]
async fn plugins_decide_how_blocks_break() -> Result<(), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    // The host caches compiled plugins next to them, and other tests run at the same time.
    let path = folder.path().join("fixture.wasm");
    fixture::build("breaking_fixture", &path)?;
    let server = server_with(&folder, Content::EMPTY, |_| ()).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let chunk = ChunkData::empty_sync(0, 0);
    (world.level.loaded_chunks).insert(MACHINE.chunk_position(), chunk);
    let place = |block: &Block| {
        world.set_block_state(&MACHINE, block.default_state.id, BlockFlags::NOTIFY_ALL);
    };
    place(&Block::BARRIER);
    let (player, _peer) = java_sound_recipient(&server, &world, "Alex")?;
    let manager = &server.plugin_manager;
    let loader = Arc::new(WasmPluginLoader::new(fixture::LINKS));
    manager.add_loader(&server, loader).await;
    let plugin = manager.try_load_plugin(&server, &path).await?;

    let rules = &world.breaking_rules;
    let rule = rules.of(&Block::STONE).ok_or("no rule for stone")?;
    assert_eq!(rule.hardness, Hardness::OfBlock);
    let hold = |item| {
        let stack = ItemStack::new(1, item);
        player.inventory().set_stack_in_hand(Hand::Right, stack);
    };
    let break_it = async || {
        let (player, world) = (player.clone(), world.clone());
        tokio::task::spawn_blocking(move || player.break_block(&world, &MACHINE)).await
    };
    hold(&Item::STONE_PICKAXE);
    assert!(!break_it().await?);
    assert!(rules.at(&MACHINE).is_some());
    // The plugin has given them its own tool
    let held = player.inventory().held_item();
    assert_eq!(held.get_item(), &Item::STICK);
    assert!(rule.is_right_tool(&held, Block::STONE.default_state, &Block::STONE));
    assert!(break_it().await?);
    assert!(rules.at(&MACHINE).is_none());

    place(&Block::STONE);
    hold(&Item::DIAMOND_PICKAXE);
    assert!(!break_it().await?);
    manager.unload_loaded(&plugin).await?;
    assert!(!rules.are_used());
    hold(&Item::DIAMOND_PICKAXE);
    assert!(break_it().await?);
    server.stop();
    server.shutdown().await;
    Ok(())
}
