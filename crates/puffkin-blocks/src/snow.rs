use puffkin_core::block::common::snow;
use puffkin_data::{
    Block, BlockDirection, BlockState, BlockStateId, block_properties::SnowLikeProperties,
};
use puffkin_macros::puffkin_block;
use puffkin_world::world::BlockFlags;

use puffkin_core::block::{
    BlockBehaviour, BlockIsReplacing, CanPlaceAtArgs, CanUpdateAtArgs,
    GetStateForNeighborUpdateArgs, OnPlaceArgs, PathComputationType, RandomTickArgs,
};

#[puffkin_block("minecraft:snow")]
pub struct LayeredSnowBlock;

impl BlockBehaviour for LayeredSnowBlock {
    fn can_place_at(&self, args: CanPlaceAtArgs<'_>) -> bool {
        snow::can_place_at(args.block_accessor, args.position)
    }

    fn can_update_at(&self, args: CanUpdateAtArgs<'_>) -> bool {
        let props = SnowLikeProperties::from_state_id(args.state_id);
        if props.layers >= 8 {
            return false;
        }
        // Vanilla `SnowLayerBlock.canBeReplaced`: clicking the snow itself requires the top face;
        // clicking a neighbour into the snow stacks from any face.
        if *args.position == args.place_context.clicked_pos {
            args.direction == BlockDirection::Up
        } else {
            true
        }
    }

    fn on_place(&self, args: OnPlaceArgs<'_>) -> BlockStateId {
        if let BlockIsReplacing::Itself(state_id) = args.replacing {
            let mut props = SnowLikeProperties::from_state_id(state_id);
            props.layers = (props.layers + 1).min(8);
            return props.to_state_id(args.block);
        }
        let mut props = SnowLikeProperties::default(args.block);
        props.layers = 1;
        props.to_state_id(&Block::SNOW)
    }

    fn random_tick(&self, args: RandomTickArgs<'_>) {
        // Snow layers melt when lit by block light above level 11,
        // e.g. from a nearby torch.
        if args.world.get_block_light_level(args.position).unwrap_or(0) > 11 {
            args.world
                .break_block(args.position, None, BlockFlags::NOTIFY_ALL);
        }
    }

    fn get_state_for_neighbor_update(
        &self,
        args: GetStateForNeighborUpdateArgs<'_>,
    ) -> BlockStateId {
        if !snow::can_place_at(args.level, args.position) {
            return Block::AIR.default_state.id;
        }
        args.state_id
    }

    fn is_pathfindable(&self, state: &BlockState, computation_type: PathComputationType) -> bool {
        computation_type == PathComputationType::Land
            && SnowLikeProperties::from_state_id(state.id).layers < 5
    }
}
