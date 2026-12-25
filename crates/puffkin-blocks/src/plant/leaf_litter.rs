use puffkin_data::{BlockDirection, BlockStateId};
use puffkin_macros::puffkin_block;
use puffkin_util::math::position::BlockPos;
use puffkin_world::world::BlockAccessor;

use puffkin_core::block::{
    BlockBehaviour, CanPlaceAtArgs, CanUpdateAtArgs, GetStateForNeighborUpdateArgs, OnPlaceArgs,
};

use super::{PlantBlockBase, segmented::Segmented};

type LeafLitterProperties = puffkin_data::block_properties::LeafLitterLikeProperties;

#[puffkin_block("minecraft:leaf_litter")]
pub struct LeafLitterBlock;

impl BlockBehaviour for LeafLitterBlock {
    fn can_place_at(&self, args: CanPlaceAtArgs<'_>) -> bool {
        PlantBlockBase::can_place_at(self, args.block_accessor, args.position)
    }

    fn can_update_at(&self, args: CanUpdateAtArgs<'_>) -> bool {
        Segmented::can_update_at(self, args)
    }

    fn on_place(&self, args: OnPlaceArgs<'_>) -> BlockStateId {
        Segmented::on_place(self, args)
    }

    fn get_state_for_neighbor_update(
        &self,
        args: GetStateForNeighborUpdateArgs<'_>,
    ) -> BlockStateId {
        PlantBlockBase::get_state_for_neighbor_update(
            self,
            args.world,
            args.position,
            args.state_id,
        )
    }
}

impl PlantBlockBase for LeafLitterBlock {
    fn can_plant_on_top(&self, accessor: &dyn BlockAccessor, pos: &BlockPos) -> bool {
        accessor
            .get_block_state(pos)
            .is_side_solid(BlockDirection::Up)
    }
}

impl Segmented for LeafLitterBlock {
    type Properties = LeafLitterProperties;
}
