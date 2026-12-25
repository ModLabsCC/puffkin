use puffkin_core::block::registry::BlockActionResult;
use puffkin_core::block::{
    BlockBehaviour, GetScreenHandlerFactoryArgs, NormalUseArgs, OnPlaceArgs, PathComputationType,
};

use puffkin_data::block_properties::WallTorchLikeProperties;
use puffkin_data::{BlockState, BlockStateId, translation};
use puffkin_inventory::player::player_inventory::PlayerInventory;
use puffkin_inventory::screen_handler::{
    InventoryPlayer, ScreenHandlerFactory, SharedScreenHandler,
};
use puffkin_macros::puffkin_block;
use puffkin_util::text::TextComponent;
use std::sync::Arc;
use std::sync::Mutex;

use puffkin_inventory::stonecutter_screen_handler::StonecutterScreenHandler;

#[puffkin_block("minecraft:stonecutter")]
pub struct StonecutterBlock;

impl BlockBehaviour for StonecutterBlock {
    fn on_place(&self, args: OnPlaceArgs<'_>) -> BlockStateId {
        let mut props = WallTorchLikeProperties::default(args.block);
        props.facing = args
            .player
            .living_entity
            .entity
            .get_horizontal_facing()
            .opposite();
        props.to_state_id(args.block)
    }

    fn normal_use(&self, args: NormalUseArgs<'_>) -> BlockActionResult {
        if let Some(factory) = self.get_screen_handler_factory(GetScreenHandlerFactoryArgs {
            server: args.server,
            world: args.world,
            block: args.block,
            position: args.position,
            player: args.player,
        }) {
            args.player.increment_stat(
                puffkin_data::statistic::StatisticCategory::Custom,
                puffkin_data::statistic::CustomStatistic::InteractWithStonecutter as i32,
                1,
            );
            args.player
                .open_handled_screen(factory.as_ref(), Some(*args.position));
        }

        BlockActionResult::Success
    }

    fn get_screen_handler_factory(
        &self,
        args: GetScreenHandlerFactoryArgs<'_>,
    ) -> Option<Box<dyn ScreenHandlerFactory>> {
        let recipe_manager = args.server.recipe_manager.clone();
        Some(Box::new(StonecutterScreenFactory(recipe_manager)))
    }

    fn is_pathfindable(&self, _state: &BlockState, _computation_type: PathComputationType) -> bool {
        false
    }
}

struct StonecutterScreenFactory(Arc<puffkin_core::server::recipe::RecipeManager>);

impl ScreenHandlerFactory for StonecutterScreenFactory {
    fn create_screen_handler(
        &self,
        sync_id: u8,
        player_inventory: &Arc<PlayerInventory>,
        _player: &dyn InventoryPlayer,
    ) -> Option<SharedScreenHandler> {
        let handler: SharedScreenHandler = Arc::new(Mutex::new(StonecutterScreenHandler::new(
            sync_id,
            player_inventory,
            Some(self.0.clone()),
        )));
        Some(handler)
    }

    fn get_display_name(&self) -> TextComponent {
        puffkin_macros::translate_cross!(
            translation::java::CONTAINER_STONECUTTER,
            translation::bedrock::CONTAINER_STONECUTTER
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support;
    use puffkin_core::{
        entity::player::Player,
        plugin::{
            BoxFuture, EventPriority, EventRwHandler,
            api::events::{inventory::InventoryOpenEvent, player::InventoryCloseEvent},
        },
        server::Server,
    };
    use puffkin_data::{dimension::Dimension, item::Item, item_stack::ItemStack};
    use puffkin_inventory::inventory::Inventory;
    use std::sync::atomic::Ordering;

    /// Opens a stonecutter with 3 stones in it.
    struct OpenStonecutter;

    fn open_stonecutter(player: &Player) {
        player.increment_screen_handler_sync_id();
        let handler = StonecutterScreenHandler::new(
            player.screen_handler_sync_id.load(Ordering::Relaxed),
            player.inventory(),
            None,
        );
        handler
            .input_inventory
            .set_stack(0, ItemStack::new(3, &Item::STONE));
        player.open_handled_screen_direct(Arc::new(Mutex::new(handler)), &TextComponent::empty());
    }

    impl EventRwHandler<InventoryOpenEvent> for OpenStonecutter {
        fn handle<'a>(
            &'a self,
            _server: &'a Arc<Server>,
            event: &'a mut InventoryOpenEvent,
        ) -> BoxFuture<'a, ()> {
            Box::pin(async move { open_stonecutter(&event.player) })
        }
    }

    impl EventRwHandler<InventoryCloseEvent> for OpenStonecutter {
        fn handle<'a>(
            &'a self,
            _server: &'a Arc<Server>,
            event: &'a mut InventoryCloseEvent,
        ) -> BoxFuture<'a, ()> {
            Box::pin(async move { open_stonecutter(&event.player) })
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn screens_opened_by_event_handlers_are_replaced_or_kept()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = test_support::server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, _peer) =
            test_support::java_sound_recipient(&server, &world, "StonecutterTest")?;
        let current_sync_id = || {
            let current = player.current_screen_handler.lock().unwrap().clone();
            let handler = current.lock().unwrap();
            handler.sync_id()
        };

        server
            .plugin_manager
            .register_blocking::<InventoryOpenEvent, _>(
                Arc::new(OpenStonecutter),
                EventPriority::Normal,
                None,
            );
        let factory = StonecutterScreenFactory(server.recipe_manager.clone());
        let installed = player.open_handled_screen(&factory, None);
        // The input of the stonecutter that the event handler opened comes back.
        assert_eq!(player.inventory().count_item(&Item::STONE), 3);
        assert_eq!(installed, Some(current_sync_id()));

        server
            .plugin_manager
            .register_blocking::<InventoryCloseEvent, _>(
                Arc::new(OpenStonecutter),
                EventPriority::Normal,
                None,
            );
        player.close_handled_screen();
        assert_eq!(
            current_sync_id(),
            player.screen_handler_sync_id.load(Ordering::Relaxed)
        );
        server.stop();
        server.shutdown().await;
        Ok(())
    }
}
