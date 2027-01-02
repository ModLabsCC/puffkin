use std::sync::Arc;

use puffkin_core::block::common::chests::has_block_on_top;
use puffkin_core::block::entities::ender_chest::{EnderChestBlockEntity, EnderChestScreenFactory};
use puffkin_core::block::{
    BlockBehaviour, GetScreenHandlerFactoryArgs, NormalUseArgs, OnPlaceArgs,
    OnSyncedBlockEventArgs, PathComputationType, registry::BlockActionResult,
};
use puffkin_data::block_properties::LadderLikeProperties;
use puffkin_data::{BlockState, BlockStateId};
use puffkin_inventory::screen_handler::ScreenHandlerFactory;
use puffkin_macros::puffkin_block;

#[puffkin_block("minecraft:ender_chest")]
pub struct EnderChestBlock;

impl BlockBehaviour for EnderChestBlock {
    fn on_place(&self, args: OnPlaceArgs<'_>) -> BlockStateId {
        let mut props = LadderLikeProperties::default(args.block);
        props.facing = args
            .player
            .living_entity
            .entity
            .get_horizontal_facing()
            .opposite();
        props.waterlogged = args.replacing.water_source();
        props.to_state_id(args.block)
    }

    fn on_synced_block_event(&self, args: OnSyncedBlockEventArgs<'_>) -> bool {
        // On the server, we don't need to do more because the client is responsible for that.
        args.r#type == Self::LID_ANIMATION_EVENT_TYPE
    }

    fn normal_use(&self, args: NormalUseArgs<'_>) -> BlockActionResult {
        if let Some(factory) = self.get_screen_handler_factory(GetScreenHandlerFactoryArgs {
            server: args.server,
            world: args.world,
            block: args.block,
            position: args.position,
            player: args.player,
        }) && args
            .player
            .open_handled_screen(factory.as_ref(), Some(*args.position))
            .is_some()
        {
            args.player.increment_stat(
                puffkin_data::statistic::StatisticCategory::Custom,
                puffkin_data::statistic::CustomStatistic::OpenEnderchest as i32,
                1,
            );
            puffkin_core::entity::common::piglin_ai::anger_nearby_piglins(
                args.world,
                args.player,
                true,
            );
        }

        BlockActionResult::Success
    }

    fn get_screen_handler_factory(
        &self,
        args: GetScreenHandlerFactoryArgs<'_>,
    ) -> Option<Box<dyn ScreenHandlerFactory>> {
        if has_block_on_top(args.world, args.position) {
            return None;
        }

        let block_entity = if let Some(be) = args.world.get_block_entity(args.position) {
            be
        } else {
            let be = Arc::new(EnderChestBlockEntity::new(*args.position));
            args.world.add_block_entity(be.clone());
            be
        };

        let block_entity = block_entity
            .as_any()
            .downcast_ref::<EnderChestBlockEntity>()?;

        let tracker = block_entity.get_tracker();
        let inventory = args.player.ender_chest_inventory();
        Some(Box::new(EnderChestScreenFactory {
            inventory: inventory.clone(),
            tracker: Some(tracker),
        }))
    }

    fn is_pathfindable(&self, _state: &BlockState, _computation_type: PathComputationType) -> bool {
        false
    }
}

impl EnderChestBlock {
    pub const LID_ANIMATION_EVENT_TYPE: u8 = 1;
}
