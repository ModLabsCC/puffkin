use puffkin_core::block::{BlockBehaviour, OnPlaceArgs, PathComputationType};
use puffkin_data::{
    BlockState, BlockStateId,
    block_properties::ConduitProperties,
    fluid::Fluid,
    tag::{self, Taggable},
};
use puffkin_macros::puffkin_block;

#[puffkin_block("minecraft:conduit")]
pub struct ConduitBlock;

impl BlockBehaviour for ConduitBlock {
    fn on_place(&self, args: OnPlaceArgs<'_>) -> BlockStateId {
        let (fluid, state) = args.world.get_fluid_and_fluid_state(args.position);
        ConduitProperties {
            waterlogged: fluid.has_tag(&tag::Fluid::MINECRAFT_WATER)
                && state.level == Fluid::WATER.default_state().level,
        }
        .to_state_id(args.block)
    }

    fn is_pathfindable(&self, _state: &BlockState, _computation_type: PathComputationType) -> bool {
        false
    }
}
