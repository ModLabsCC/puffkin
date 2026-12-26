use crate::plant::PlantBlockBase;
use puffkin_core::block::GetStateForNeighborUpdateArgs;
use puffkin_core::block::{BlockBehaviour, CanPlaceAtArgs};
use puffkin_data::BlockStateId;
use puffkin_data::tag::{self, Taggable};
use puffkin_macros::puffkin_block;
#[puffkin_block("minecraft:nether_sprouts")]
pub struct NetherSproutsBlock;

impl BlockBehaviour for NetherSproutsBlock {
    fn can_place_at(&self, args: CanPlaceAtArgs<'_>) -> bool {
        <Self as PlantBlockBase>::can_place_at(self, args.block_accessor, args.position)
    }
    fn get_state_for_neighbor_update(
        &self,
        args: GetStateForNeighborUpdateArgs<'_>,
    ) -> BlockStateId {
        <Self as PlantBlockBase>::get_state_for_neighbor_update(
            self,
            args.level,
            args.position,
            args.state_id,
        )
    }
}
impl PlantBlockBase for NetherSproutsBlock {
    fn can_plant_on_top(
        &self,
        block_accessor: &dyn puffkin_world::world::BlockAccessor,
        pos: &puffkin_util::math::position::BlockPos,
    ) -> bool {
        let block = block_accessor.get_block(pos);
        block.has_tag(&tag::Block::MINECRAFT_SUPPORTS_NETHER_SPROUTS)
    }
}
