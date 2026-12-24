use crate::block::blocks::iron_bars::{placed_bars_state, updated_bars_state};
use crate::block::{
    BlockBehaviour, GetStateForNeighborUpdateArgs, OnPlaceArgs, PathComputationType,
};
use puffkin_data::{BlockState, BlockStateId};
use puffkin_macros::puffkin_block_from_tag;

#[puffkin_block_from_tag("c:glass_panes")]
pub struct GlassPaneBlock;

impl BlockBehaviour for GlassPaneBlock {
    fn on_place(&self, args: OnPlaceArgs<'_>) -> BlockStateId {
        placed_bars_state(&args)
    }

    fn get_state_for_neighbor_update(
        &self,
        args: GetStateForNeighborUpdateArgs<'_>,
    ) -> BlockStateId {
        updated_bars_state(&args)
    }

    fn is_pathfindable(&self, _state: &BlockState, _computation_type: PathComputationType) -> bool {
        false
    }
}
