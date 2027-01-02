use puffkin_data::{
    Block, BlockId, BlockState, BlockStateId, Rotation,
    block_properties::{Axis, PaleOakWoodLikeProperties},
};

use puffkin_core::block::{BlockBehaviour, BlockMetadata, OnPlaceArgs};

pub struct InfestedBlock;

impl BlockMetadata for InfestedBlock {
    fn ids() -> Box<[BlockId]> {
        BlockId::INFESTED_BLOCKS.into()
    }
}

impl BlockBehaviour for InfestedBlock {
    fn on_place(&self, args: OnPlaceArgs<'_>) -> BlockStateId {
        if args.block.works_like(&Block::INFESTED_DEEPSLATE) {
            let mut props = PaleOakWoodLikeProperties::default(args.block);
            props.axis = args.direction.to_axis();
            props.to_state_id(args.block)
        } else {
            args.block.default_state.id
        }
    }

    fn rotate(
        &self,
        block: &Block,
        state_id: BlockStateId,
        rotation: Rotation,
    ) -> &'static BlockState {
        if block.works_like(&Block::INFESTED_DEEPSLATE) {
            let mut props = PaleOakWoodLikeProperties::from_state_id(state_id);
            if matches!(
                rotation,
                Rotation::Clockwise90 | Rotation::CounterClockwise90
            ) {
                props.axis = match props.axis {
                    Axis::X => Axis::Z,
                    Axis::Z => Axis::X,
                    Axis::Y => Axis::Y,
                };
            }
            BlockState::from_id(props.to_state_id(block))
        } else {
            BlockState::from_id(state_id)
        }
    }
}
