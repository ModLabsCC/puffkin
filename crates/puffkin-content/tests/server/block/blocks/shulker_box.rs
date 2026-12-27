use std::sync::Arc;

use puffkin_core::block::entities::shulker_box::ShulkerBoxBlockEntity;
use puffkin_data::dimension::Dimension;
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_inventory::Inventory;
use puffkin_inventory::generic_container_screen_handler::create_shulker_box;
use puffkin_inventory::screen_handler::ScreenHandler;
use puffkin_protocol::java::server::play::SlotActionType;
use puffkin_util::math::position::BlockPos;

use crate::test_support::{java_sound_recipient, server};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shulker_boxes_cannot_hold_shulker_boxes() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let (player, _stream) = java_sound_recipient(&server, &world, "BoxPacker")?;

    let shulker_box = Arc::new(ShulkerBoxBlockEntity::new(BlockPos::new(0, 64, 0)));
    let mut menu = create_shulker_box(1, &player.inventory, shulker_box.clone(), player.as_ref());
    for (item, fits) in [(&Item::RED_SHULKER_BOX, false), (&Item::STONE, true)] {
        let cursor = ItemStack::new(1, item);
        *menu.get_behaviour().cursor_stack.lock().unwrap() = cursor;
        menu.on_slot_click(0, 0, SlotActionType::Pickup, player.as_ref());
        assert_eq!(!shulker_box.get_stack(0).is_empty(), fits);
    }

    server.stop();
    server.shutdown().await;
    Ok(())
}
