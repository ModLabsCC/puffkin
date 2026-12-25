use std::sync::Arc;
use std::sync::Mutex;

use puffkin_core::block::{BlockBehaviour, NormalUseArgs, registry::BlockActionResult};
use puffkin_core::block::{
    GetComparatorOutputArgs, GetScreenHandlerFactoryArgs, PathComputationType,
};

use puffkin_data::BlockState;
use puffkin_data::translation;
use puffkin_inventory::Inventory;
use puffkin_inventory::player::player_inventory::PlayerInventory;
use puffkin_inventory::screen_handler::{
    InventoryPlayer, ScreenHandlerFactory, SharedScreenHandler,
};
use puffkin_macros::puffkin_block;
use puffkin_util::text::TextComponent;

struct BrewingScreenFactory(
    Arc<dyn Inventory>,
    Arc<dyn puffkin_core::block::entities::PropertyDelegate>,
);

impl ScreenHandlerFactory for BrewingScreenFactory {
    fn create_screen_handler(
        &self,
        sync_id: u8,
        player_inventory: &Arc<PlayerInventory>,
        _player: &dyn InventoryPlayer,
    ) -> Option<SharedScreenHandler> {
        let inventory = self.0.clone();
        puffkin_inventory::brewing::create_brewing(sync_id, player_inventory, inventory, &self.1)
            .map(|handler| Arc::new(Mutex::new(handler)) as SharedScreenHandler)
    }

    fn get_display_name(&self) -> TextComponent {
        puffkin_macros::translate_cross!(
            translation::java::CONTAINER_BREWING,
            translation::bedrock::CONTAINER_BREWING
        )
    }
}

#[puffkin_block("minecraft:brewing_stand")]
pub struct BrewingStandBlock;

impl BlockBehaviour for BrewingStandBlock {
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
                puffkin_data::statistic::CustomStatistic::InteractWithBrewingstand as i32,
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
        let block_entity = args.world.get_block_entity(args.position)?;
        let inventory = block_entity.clone().get_inventory()?;
        let pd = block_entity.to_property_delegate()?;
        Some(Box::new(BrewingScreenFactory(inventory, pd)))
    }

    fn get_comparator_output(&self, args: GetComparatorOutputArgs<'_>) -> Option<u8> {
        puffkin_core::block::container_comparator_output(&args)
    }

    fn is_pathfindable(&self, _state: &BlockState, _computation_type: PathComputationType) -> bool {
        false
    }
}
