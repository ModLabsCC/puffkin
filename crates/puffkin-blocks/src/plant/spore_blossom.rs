use crate::plant::PlantBlockBase;
use puffkin_core::block::GetStateForNeighborUpdateArgs;
use puffkin_core::block::{BlockBehaviour, CanPlaceAtArgs};
use puffkin_data::tag::Taggable;
use puffkin_data::{Block, BlockDirection, BlockStateId, tag};
use puffkin_macros::puffkin_block;
use puffkin_util::math::position::BlockPos;
use puffkin_world::world::BlockAccessor;

#[puffkin_block("minecraft:spore_blossom")]
pub struct SporeBlossomBlock;

impl BlockBehaviour for SporeBlossomBlock {
    fn can_place_at(&self, args: CanPlaceAtArgs<'_>) -> bool {
        <Self as PlantBlockBase>::can_place_at(self, args.block_accessor, args.position)
    }
    fn get_state_for_neighbor_update(
        &self,
        args: GetStateForNeighborUpdateArgs<'_>,
    ) -> BlockStateId {
        if args.direction == BlockDirection::Up
            && !<Self as PlantBlockBase>::can_place_at(self, args.world, args.position)
        {
            return Block::AIR.default_state.id;
        }
        args.state_id
    }
}
impl PlantBlockBase for SporeBlossomBlock {
    fn can_plant_on_top(
        &self,
        _block_accessor: &dyn puffkin_world::world::BlockAccessor,
        _pos: &puffkin_util::math::position::BlockPos,
    ) -> bool {
        false
    }
    fn can_place_at(&self, block_accessor: &dyn BlockAccessor, block_pos: &BlockPos) -> bool {
        let ceiling_state = block_accessor.get_block_state(&block_pos.up());
        let here_state = block_accessor.get_block_state(block_pos);
        ceiling_state.is_center_solid(BlockDirection::Down)
            && !puffkin_data::fluid::Fluid::of_block_state(here_state.id)
                .has_tag(&tag::Fluid::MINECRAFT_WATER)
    }
}
