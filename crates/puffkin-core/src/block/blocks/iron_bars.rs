use crate::block::blocks::fences::set_connected;
use crate::block::blocks::weathering_copper::change_over_time;
use crate::block::{
    BlockBehaviour, GetStateForNeighborUpdateArgs, OnPlaceArgs, PathComputationType,
    RandomTickArgs, is_exception_for_connection,
};
use puffkin_data::tag::Taggable;
use puffkin_data::{BlockDirection, BlockState, BlockStateId, HorizontalFacingExt, tag};
use puffkin_macros::puffkin_block_from_tag;

type IronBarsProperties = puffkin_data::block_properties::OakFenceLikeProperties;

#[puffkin_block_from_tag("minecraft:bars")]
pub struct IronBarsBlock;

impl BlockBehaviour for IronBarsBlock {
    fn on_place(&self, args: OnPlaceArgs<'_>) -> BlockStateId {
        placed_bars_state(&args)
    }

    fn get_state_for_neighbor_update(
        &self,
        args: GetStateForNeighborUpdateArgs<'_>,
    ) -> BlockStateId {
        updated_bars_state(&args)
    }

    fn random_tick(&self, args: RandomTickArgs<'_>) {
        change_over_time(args.world, args.position, args.block);
    }

    fn is_pathfindable(&self, _state: &BlockState, _computation_type: PathComputationType) -> bool {
        false
    }
}

/// Vanilla `IronBarsBlock.getStateForPlacement`, also for glass panes.
pub(super) fn placed_bars_state(args: &OnPlaceArgs<'_>) -> BlockStateId {
    let mut props = IronBarsProperties::default(args.block);
    props.waterlogged = args.replacing.water_source();
    for direction in BlockDirection::horizontal() {
        let neighbor = args
            .world
            .get_block_state(&args.position.offset(direction.to_offset()));
        let connected = attaches_to(neighbor, direction.to_block_direction());
        set_connected(&mut props, direction, connected);
    }
    props.to_state_id(args.block)
}

/// Vanilla `IronBarsBlock.updateShape`, also for glass panes.
pub(super) fn updated_bars_state(args: &GetStateForNeighborUpdateArgs<'_>) -> BlockStateId {
    let Some(direction) = args.direction.to_horizontal_facing() else {
        return args.state_id;
    };
    let mut props = IronBarsProperties::from_state_id(args.state_id);
    let connected = attaches_to(args.neighbor_state_id.to_state(), args.direction);
    set_connected(&mut props, direction, connected);
    props.to_state_id(args.block)
}

/// Whether vanilla's `IronBarsBlock` connects to the neighbor in `direction`.
fn attaches_to(neighbor: &BlockState, direction: BlockDirection) -> bool {
    let block = neighbor.id.to_block();
    (!is_exception_for_connection(block) && neighbor.is_side_solid(direction.opposite()))
        || block.has_tag(&tag::Block::MINECRAFT_BARS)
        || block.has_tag(&tag::Block::C_GLASS_PANES)
        || block.has_tag(&tag::Block::MINECRAFT_WALLS)
}
