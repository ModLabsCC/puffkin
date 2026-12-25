use puffkin_data::BlockStateId;
use puffkin_data::block_properties::{VaultLikeProperties, VaultState};
use puffkin_macros::puffkin_block;

use puffkin_core::block::entities::vault::VaultBlockEntity;
use puffkin_core::block::registry::BlockActionResult;
use puffkin_core::block::{BlockBehaviour, OnPlaceArgs, UseWithItemArgs};

#[puffkin_block("minecraft:vault")]
pub struct VaultBlock;

impl BlockBehaviour for VaultBlock {
    fn on_place(&self, args: OnPlaceArgs<'_>) -> BlockStateId {
        let mut props = VaultLikeProperties::default(args.block);
        props.facing = args
            .player
            .living_entity
            .entity
            .get_horizontal_facing()
            .opposite();
        props.to_state_id(args.block)
    }

    fn use_with_item(&self, args: UseWithItemArgs<'_>) -> BlockActionResult {
        if args.item_stack.is_empty() {
            return BlockActionResult::PassToDefaultBlockAction;
        }
        let state_id = args.world.get_block_state_id(args.position);
        let props = VaultLikeProperties::from_state_id(state_id);
        if props.vault_state != VaultState::Active {
            return BlockActionResult::PassToDefaultBlockAction;
        }

        let Some(block_entity) = args.world.get_block_entity(args.position) else {
            return BlockActionResult::PassToDefaultBlockAction;
        };
        let Some(vault_entity) = block_entity.as_any().downcast_ref::<VaultBlockEntity>() else {
            return BlockActionResult::PassToDefaultBlockAction;
        };

        vault_entity.try_insert_key(args.world, args.player, args.item_stack);

        BlockActionResult::SuccessServer
    }
}
