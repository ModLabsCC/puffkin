use puffkin_core::block::common::chests::{unpack_loot_table, unpack_loot_table_for_menu};
use puffkin_core::entity::common::shulker;
use std::sync::Arc;
use std::sync::Mutex;

use puffkin_core::block::{BlockBehaviour, NormalUseArgs, registry::BlockActionResult};
use puffkin_core::block::{
    GetComparatorOutputArgs, GetScreenHandlerFactoryArgs, OnPlaceArgs, OnSyncedBlockEventArgs,
    PlayerWillDestroyArgs,
};

use puffkin_core::block::entities::shulker_box::ShulkerBoxBlockEntity;
use puffkin_core::world::World;
use puffkin_data::block_properties::ShulkerBoxProperties;
use puffkin_data::translation;
use puffkin_data::{BlockDirection, BlockState, BlockStateId, FacingExt};
use puffkin_inventory::Inventory;
use puffkin_inventory::generic_container_screen_handler::create_shulker_box;
use puffkin_inventory::player::player_inventory::PlayerInventory;
use puffkin_inventory::screen_handler::{
    InventoryPlayer, ScreenHandlerFactory, SharedScreenHandler,
};
use puffkin_macros::puffkin_block_from_tag;
use puffkin_util::math::boundingbox::BoundingBox;
use puffkin_util::math::position::BlockPos;
use puffkin_util::text::TextComponent;

struct ShulkerBoxScreenFactory {
    inventory: Arc<dyn Inventory>,
    loot_pending: bool,
}

impl ScreenHandlerFactory for ShulkerBoxScreenFactory {
    fn create_screen_handler(
        &self,
        sync_id: u8,
        player_inventory: &Arc<PlayerInventory>,
        player: &dyn InventoryPlayer,
    ) -> Option<SharedScreenHandler> {
        if self.loot_pending && player.is_spectator() {
            return None;
        }
        let handler = create_shulker_box(sync_id, player_inventory, self.inventory.clone(), player);
        let screen_handler_arc = Arc::new(Mutex::new(handler));

        Some(screen_handler_arc as SharedScreenHandler)
    }

    fn get_display_name(&self) -> TextComponent {
        puffkin_macros::translate_cross!(
            translation::java::CONTAINER_SHULKERBOX,
            translation::bedrock::CONTAINER_SHULKERBOX
        )
    }
}

#[puffkin_block_from_tag("minecraft:shulker_boxes")]
pub struct ShulkerBoxBlock;

type EndRodLikeProperties = puffkin_data::block_properties::EndRodLikeProperties;

impl BlockBehaviour for ShulkerBoxBlock {
    fn on_place(&self, args: OnPlaceArgs<'_>) -> BlockStateId {
        let mut props = EndRodLikeProperties::default(args.block);
        props.facing = args.direction.to_facing().opposite();
        props.to_state_id(args.block)
    }

    fn on_synced_block_event(&self, args: OnSyncedBlockEventArgs<'_>) -> bool {
        if args.r#type == ShulkerBoxBlockEntity::OPEN_ANIMATION_EVENT_TYPE
            && let Some(entity) = args.world.get_block_entity(args.position)
            && let Some(shulker_box) = entity.as_any().downcast_ref::<ShulkerBoxBlockEntity>()
        {
            shulker_box.trigger_event(args.data);
            return true;
        }
        false
    }

    fn player_will_destroy(&self, args: PlayerWillDestroyArgs<'_>) -> &'static BlockState {
        // The dropped box holds the player's loot instead of the loot table.
        if !args.player.has_infinite_materials()
            && let Some(entity) = args.world.get_block_entity(args.position)
        {
            unpack_loot_table(args.world, entity.as_ref(), Some(args.player));
        }
        args.state
    }

    fn normal_use(&self, args: NormalUseArgs<'_>) -> BlockActionResult {
        if !Self::can_open(args.world, args.position) {
            return BlockActionResult::Success;
        }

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
                puffkin_data::statistic::CustomStatistic::OpenShulkerBox as i32,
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
        let block_entity = args.world.get_block_entity(args.position)?;
        let loot_pending =
            unpack_loot_table_for_menu(args.world, block_entity.as_ref(), args.player);
        let inventory = block_entity.get_inventory()?;
        Some(Box::new(ShulkerBoxScreenFactory {
            inventory,
            loot_pending,
        }))
    }

    fn get_comparator_output(&self, args: GetComparatorOutputArgs<'_>) -> Option<u8> {
        puffkin_core::block::container_comparator_output(&args)
    }
}

impl ShulkerBoxBlock {
    const LID_OPEN_PROGRESS: f32 = 0.5;
    const LID_OPEN_INSET: f64 = 1.0E-6;

    fn can_open(world: &World, position: &BlockPos) -> bool {
        if let Some(block_entity) = world.get_block_entity(position)
            && let Some(shulker_box) = block_entity
                .as_any()
                .downcast_ref::<ShulkerBoxBlockEntity>()
            && !shulker_box.is_closed()
        {
            return true;
        }

        let state = world.get_block_state(position);
        let facing = ShulkerBoxProperties::from_state_id(state.id)
            .facing
            .to_block_direction();
        let lid_open_bounding_box = Self::lid_open_bounding_box(position, facing);

        world.no_block_collision(lid_open_bounding_box)
            && world.no_entity_collision(None, lid_open_bounding_box)
    }

    /// Vanilla `Shulker.getProgressDeltaAabb(1.0, facing, 0.0, 0.5, bottom center)`:
    /// the half of the neighbouring block the lid opens into.
    fn lid_open_bounding_box(position: &BlockPos, facing: BlockDirection) -> BoundingBox {
        shulker::progress_aabb(1.0, facing, 0.0, Self::LID_OPEN_PROGRESS, position.to_f64())
            .contract_all(Self::LID_OPEN_INSET)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lid_open_bounding_box_matches_vanilla() {
        let position = BlockPos::new(0, 64, 0);
        let cases = [
            (BlockDirection::Up, [0.0, 65.0, 0.0], [1.0, 65.5, 1.0]),
            (BlockDirection::Down, [0.0, 63.5, 0.0], [1.0, 64.0, 1.0]),
            (BlockDirection::North, [0.0, 64.0, -0.5], [1.0, 65.0, 0.0]),
            (BlockDirection::South, [0.0, 64.0, 1.0], [1.0, 65.0, 1.5]),
            (BlockDirection::West, [-0.5, 64.0, 0.0], [0.0, 65.0, 1.0]),
            (BlockDirection::East, [1.0, 64.0, 0.0], [1.5, 65.0, 1.0]),
        ];

        for (facing, min, max) in cases {
            let bounds = ShulkerBoxBlock::lid_open_bounding_box(&position, facing);
            let inset = ShulkerBoxBlock::LID_OPEN_INSET;
            let close = |a: f64, b: f64| (a - b).abs() < 1.0e-9;
            assert!(close(bounds.min.x, min[0] + inset));
            assert!(close(bounds.min.y, min[1] + inset));
            assert!(close(bounds.min.z, min[2] + inset));
            assert!(close(bounds.max.x, max[0] - inset));
            assert!(close(bounds.max.y, max[1] - inset));
            assert!(close(bounds.max.z, max[2] - inset));
        }
    }
}
