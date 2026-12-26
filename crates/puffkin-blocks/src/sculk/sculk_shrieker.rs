use puffkin_core::block::common::sculk_shrieker;
use std::sync::Arc;

use puffkin_core::block::{
    BlockBehaviour, BlockIsReplacing, BlockMetadata, OnEntityStepArgs, OnPlaceArgs,
    OnScheduledTickArgs,
};
use puffkin_core::world::World;
use puffkin_data::{BlockId, BlockStateId, block_properties::SculkShriekerLikeProperties};
use puffkin_util::math::position::BlockPos;
use puffkin_world::world::BlockFlags;

pub struct SculkShriekerBlock;

impl BlockMetadata for SculkShriekerBlock {
    fn ids() -> Box<[BlockId]> {
        [BlockId::SCULK_SHRIEKER].into()
    }
}

impl SculkShriekerBlock {
    fn try_respond(world: &Arc<World>, pos: &BlockPos, can_summon: bool) {
        let warning_level = sculk_shrieker::with_shrieker(world, pos, |shrieker| {
            *shrieker
                .warning_level
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
        });
        if let Some(warning_level) = warning_level
            && can_summon
        {
            sculk_shrieker::respond(world, pos, warning_level);
        }
    }
}

impl BlockBehaviour for SculkShriekerBlock {
    fn on_place(&self, args: OnPlaceArgs<'_>) -> BlockStateId {
        let mut props = SculkShriekerLikeProperties::default(args.block);
        props.shrieking = false;
        props.waterlogged = matches!(args.replacing, BlockIsReplacing::Water(_));
        props.to_state_id(args.block)
    }

    fn on_entity_step(&self, args: OnEntityStepArgs<'_>) {
        if args.entity.disturbs_blocks()
            && let Some(player) = sculk_shrieker::try_get_player(args.world, args.entity)
        {
            sculk_shrieker::try_shriek(args.world, args.position, &player);
        }
    }

    fn on_scheduled_tick(&self, args: OnScheduledTickArgs<'_>) {
        let state = args.world.get_block_state(args.position);
        let mut props = SculkShriekerLikeProperties::from_state_id(state.id);
        if props.shrieking {
            props.shrieking = false;
            args.world.set_block_state(
                args.position,
                props.to_state_id(args.block),
                BlockFlags::NOTIFY_ALL,
            );
            Self::try_respond(args.world, args.position, props.can_summon);
        }
    }
}
