//! Runs `solid_box_fixture` of `puffkin-plugin-api` on the real host.
//!
//! The fixture is compiled for `wasm32-wasip3`, so the first run needs
//! `rustup target add wasm32-wasip3`

// The Android emulator job has no cargo to build the fixture with
#![cfg(not(target_os = "android"))]

mod fixture;

use std::{error::Error, sync::Arc};

use puffkin_core::{
    content::Content, entity::projectile::HitSurface,
    plugin::player::player_interact_entity_event::PlayerInteractEntityEvent, world::World,
};
use puffkin_data::dimension::Dimension;
use puffkin_protocol::java::server::play::ActionType;
use puffkin_test_support::{HANG_TIMEOUT, java_sound_recipient, server_with, wait_until};
use puffkin_util::{Hand, math::vector3::Vector3};
use puffkin_wasm_host::WasmPluginLoader;
use puffkin_world::clip::ClipBlock;

/// The entity that is hit from the east at a height, and how far west that is.
fn hit(world: &World, y: f64, z: f64) -> Option<(i32, f64)> {
    let (from, to) = (Vector3::new(12.0, y, z), Vector3::new(8.5, y, z));
    match world.clip_projectile(from, to, ClipBlock::Collider) {
        (hit, HitSurface::SolidBox(id)) => Some((id, hit.location.x)),
        _ => None,
    }
}

fn surface(world: &World, y: f64, z: f64) -> Option<f64> {
    hit(world, y, z).map(|(_, x)| (x * 1000.0).round() / 1000.0)
}

#[tokio::test(flavor = "multi_thread")]
async fn boxes_of_plugins_are_solid_until_they_unload() -> Result<(), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    // The host caches compiled plugins next to them, and other tests run at the same time.
    let path = folder.path().join("fixture.wasm");
    fixture::build("solid_box_fixture", &path)?;
    let server = server_with(&folder, Content::EMPTY, |_| ()).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let (player, _peer) = java_sound_recipient(&server, &world, "Alex")?;
    let manager = &server.plugin_manager;
    let loader = Arc::new(WasmPluginLoader::new(fixture::LINKS));
    manager.add_loader(&server, loader).await;
    let plugin = manager.try_load_plugin(&server, &path).await?;

    let click = async |y: f64, z: f64, action| {
        let (id, _) = hit(&world, y, z).ok_or("nothing there")?;
        let target = world.solid_boxes.get_clicked(id).ok_or("not clicked")?;
        let event =
            PlayerInteractEntityEvent::new(&player, target, action, None, false, Hand::Right);
        let event = manager.fire(&server, event).await;
        event.cancelled.then_some(()).ok_or("not handled")
    };
    let (button, door) = ((65.1, 8.5), (64.5, 8.1));
    let is_at = |(y, z): (f64, f64), x: Option<f64>| surface(&world, y, z) == x;
    assert!(is_at(button, Some(9.1)) && is_at(door, Some(9.0)));

    click(button.0, button.1, ActionType::Interact).await?;
    wait_until(HANG_TIMEOUT, || is_at(door, Some(9.2))).await?;
    assert!(is_at(button, Some(9.0)));
    click(door.0, door.1, ActionType::Attack).await?;
    wait_until(HANG_TIMEOUT, || is_at(door, None)).await?;
    assert!(is_at((74.5, 8.1), Some(9.2)));
    click(75.1, 8.5, ActionType::Interact).await?;
    wait_until(HANG_TIMEOUT, || is_at((75.1, 8.5), None)).await?;
    assert!(is_at((80.5, 8.5), None) && is_at((90.5, 8.5), Some(9.0)));

    manager.unload_loaded(&plugin).await?;
    assert!(world.solid_boxes.is_empty());
    server.stop();
    server.shutdown().await;
    Ok(())
}
