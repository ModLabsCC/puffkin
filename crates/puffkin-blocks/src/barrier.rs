use puffkin_core::block::{BlockBehaviour, GetStateForNeighborUpdateArgs, OnPlaceArgs};
use puffkin_data::BlockStateId;
use puffkin_data::block_properties::MangroveRootsLikeProperties as BarrierLikeProperties;
use puffkin_macros::puffkin_block;

#[puffkin_block("minecraft:barrier")]
pub struct BarrierBlock;

impl BlockBehaviour for BarrierBlock {
    fn on_place(&self, args: OnPlaceArgs<'_>) -> BlockStateId {
        let mut props = BarrierLikeProperties::default(args.block);
        props.waterlogged = args.replacing.water_source();
        props.to_state_id(args.block)
    }

    fn get_state_for_neighbor_update(
        &self,
        args: GetStateForNeighborUpdateArgs<'_>,
    ) -> BlockStateId {
        let props = BarrierLikeProperties::from_state_id(args.state_id);
        props.to_state_id(args.block)
    }
}
