use puffkin_data::tag::{self, Taggable};
use puffkin_data::{Block, BlockId, BlockStateId, fluid::Fluid};
use puffkin_macros::puffkin_block;
use puffkin_util::math::position::BlockPos;
use puffkin_world::world::{BlockAccessor, BlockFlags};

use crate::plant::PlantBlockBase;
use puffkin_core::block::GetStateForNeighborUpdateArgs;

use puffkin_core::block::{BlockBehaviour, CanPlaceAtArgs, OnEntityCollisionArgs};

#[puffkin_block("minecraft:lily_pad")]
pub struct LilyPadBlock;

impl BlockBehaviour for LilyPadBlock {
    fn on_entity_collision(&self, args: OnEntityCollisionArgs<'_>) {
        if args
            .entity
            .get_entity()
            .entity_type
            .has_tag(&tag::EntityType::MINECRAFT_BOAT)
        {
            args.world
                .break_block(args.position, None, BlockFlags::NOTIFY_ALL);
        }
    }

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

impl PlantBlockBase for LilyPadBlock {
    fn can_plant_on_top(&self, block_accessor: &dyn BlockAccessor, pos: &BlockPos) -> bool {
        let (block, state) = block_accessor.get_block_and_state(pos);
        let above_state = block_accessor.get_block_state(&pos.up());
        let above_fluid = Fluid::of_block_state(above_state.id);
        let is_source_water = (block == &Block::WATER && state.id == Block::WATER.default_state.id)
            || state.is_waterlogged()
            || matches!(
                block.base_id(),
                BlockId::KELP
                    | BlockId::KELP_PLANT
                    | BlockId::SEAGRASS
                    | BlockId::TALL_SEAGRASS
                    | BlockId::BUBBLE_COLUMN
            );
        (is_source_water || block.has_tag(&tag::Block::MINECRAFT_SUPPORTS_LILY_PAD))
            && *above_fluid == Fluid::EMPTY
    }
}
