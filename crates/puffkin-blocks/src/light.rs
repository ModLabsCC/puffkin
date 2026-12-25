use std::borrow::Cow;

use puffkin_data::block_properties::LightLikeProperties;
use puffkin_data::data_component_impl::BlockStateImpl;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::{Block, BlockStateId};
use puffkin_macros::puffkin_block;
use puffkin_util::{GameMode, PermissionLvl};
use puffkin_world::world::BlockFlags;

use puffkin_core::block::registry::BlockActionResult;
use puffkin_core::block::{BlockBehaviour, NormalUseArgs, OnPlaceArgs, block_item_stack};

#[puffkin_block("minecraft:light")]
pub struct LightBlock;

impl BlockBehaviour for LightBlock {
    fn on_place(&self, args: OnPlaceArgs<'_>) -> BlockStateId {
        let mut props = LightLikeProperties::default(args.block);
        props.waterlogged = args.replacing.water_source();
        props.to_state_id(args.block)
    }

    fn normal_use(&self, args: NormalUseArgs<'_>) -> BlockActionResult {
        if args.player.gamemode.load() == GameMode::Creative
            && args.player.permission_lvl.load() >= PermissionLvl::Two
        {
            let state_id = args.world.get_block_state_id(args.position);
            let mut props = LightLikeProperties::from_state_id(state_id);
            props.level = (props.level + 1) % 16;
            args.world.set_block_state(
                args.position,
                props.to_state_id(args.block),
                BlockFlags::NOTIFY_LISTENERS,
            );
            BlockActionResult::SuccessServer
        } else {
            BlockActionResult::Consume
        }
    }

    fn get_clone_item_stack(&self, block: &Block, state_id: BlockStateId) -> Option<ItemStack> {
        let level = LightLikeProperties::from_state_id(state_id).level;
        let mut stack = block_item_stack(block)?;
        stack.set_data_component(BlockStateImpl {
            properties: Cow::Owned(vec![(
                Cow::Borrowed("level"),
                Cow::Owned(level.to_string()),
            )]),
        });
        Some(stack)
    }
}
