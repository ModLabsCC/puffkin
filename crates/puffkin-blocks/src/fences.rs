use puffkin_core::block::registry::BlockActionResult;
use puffkin_core::block::{
    BlockBehaviour, GetStateForNeighborUpdateArgs, NormalUseArgs, OnPlaceArgs, PathComputationType,
    is_exception_for_connection,
};
use puffkin_core::item::items::lead::LeadItem;
use puffkin_data::block_properties::HorizontalFacing;
use puffkin_data::tag::Taggable;
use puffkin_data::{Block, BlockDirection, BlockState, BlockStateId, HorizontalFacingExt, tag};
use puffkin_macros::puffkin_block_from_tag;

type FenceGateProperties = puffkin_data::block_properties::OakFenceGateLikeProperties;
type FenceProperties = puffkin_data::block_properties::OakFenceLikeProperties;

#[puffkin_block_from_tag("minecraft:fences")]
pub struct FenceBlock;

impl BlockBehaviour for FenceBlock {
    fn on_place(&self, args: OnPlaceArgs<'_>) -> BlockStateId {
        let mut fence_props = FenceProperties::default(args.block);
        fence_props.waterlogged = args.replacing.water_source();

        for direction in BlockDirection::horizontal() {
            let (block, state) = args
                .world
                .get_block_and_state(&args.position.offset(direction.to_offset()));
            let connected = connects_to(args.block, block, state, direction.to_block_direction());
            set_connected(&mut fence_props, direction, connected);
        }
        fence_props.to_state_id(args.block)
    }

    fn get_state_for_neighbor_update(
        &self,
        args: GetStateForNeighborUpdateArgs<'_>,
    ) -> BlockStateId {
        let Some(direction) = args.direction.to_horizontal_facing() else {
            return args.state_id;
        };
        let mut fence_props = FenceProperties::from_state_id(args.state_id);
        let neighbor = args.neighbor_state_id;
        let connected = connects_to(
            args.block,
            neighbor.to_block(),
            neighbor.to_state(),
            args.direction,
        );
        set_connected(&mut fence_props, direction, connected);
        fence_props.to_state_id(args.block)
    }

    fn is_pathfindable(&self, _state: &BlockState, _computation_type: PathComputationType) -> bool {
        false
    }

    fn normal_use(&self, args: NormalUseArgs<'_>) -> BlockActionResult {
        LeadItem::bind_player_mobs(args.player, args.world, *args.position)
    }
}

/// Sets one side of a fence, pane or bars.
pub(super) const fn set_connected(
    props: &mut FenceProperties,
    direction: HorizontalFacing,
    connected: bool,
) {
    match direction {
        HorizontalFacing::North => props.north = connected,
        HorizontalFacing::South => props.south = connected,
        HorizontalFacing::West => props.west = connected,
        HorizontalFacing::East => props.east = connected,
    }
}

fn is_same_fence(from: &Block, to: &Block) -> bool {
    to.has_tag(&tag::Block::MINECRAFT_FENCES)
        && (from.has_tag(&tag::Block::MINECRAFT_WOODEN_FENCES)
            == to.has_tag(&tag::Block::MINECRAFT_WOODEN_FENCES))
}

fn connects_to(from: &Block, to: &Block, to_state: &BlockState, direction: BlockDirection) -> bool {
    let same_fence = is_same_fence(from, to);
    let gate = to.has_tag(&tag::Block::MINECRAFT_FENCE_GATES) && {
        let fence_gate_props = FenceGateProperties::from_state_id(to_state.id);
        BlockDirection::from_cardinal_direction(fence_gate_props.facing).to_axis()
            == direction.rotate_clockwise().to_axis()
    };
    (!is_exception_for_connection(to) && to_state.is_side_solid(direction.opposite()))
        || same_fence
        || gate
}
