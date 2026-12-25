use puffkin_core::block::{
    BlockBehaviour, GetStateForNeighborUpdateArgs, OnPlaceArgs, PathComputationType,
    is_exception_for_connection,
};
use puffkin_core::world::World;
use puffkin_data::block_properties::EastWall;
use puffkin_data::block_properties::HorizontalFacing;
use puffkin_data::block_properties::NorthWall;
use puffkin_data::block_properties::SouthWall;
use puffkin_data::block_properties::WestWall;
use puffkin_data::tag::Taggable;
use puffkin_data::{Block, BlockDirection, BlockState, BlockStateId, tag};
use puffkin_macros::puffkin_block_from_tag;
use puffkin_util::math::boundingbox::BoundingBox;
use puffkin_util::math::position::BlockPos;

type FenceGateProperties = puffkin_data::block_properties::OakFenceGateLikeProperties;
type FenceLikeProperties = puffkin_data::block_properties::OakFenceLikeProperties;
type WallProperties = puffkin_data::block_properties::SnowBrickWallLikeProperties;

#[puffkin_block_from_tag("minecraft:walls")]
pub struct WallBlock;

impl BlockBehaviour for WallBlock {
    fn on_place(&self, args: OnPlaceArgs<'_>) -> BlockStateId {
        let mut wall_props = WallProperties::default(args.block);
        wall_props.waterlogged = args.replacing.water_source();

        compute_wall_state(wall_props, args.world, args.block, args.position, |side| {
            let (block, state) = args
                .world
                .get_block_and_state(&args.position.offset(side.to_offset()));
            is_connected(args.block, side, block, state)
        })
    }

    fn get_state_for_neighbor_update(
        &self,
        args: GetStateForNeighborUpdateArgs<'_>,
    ) -> BlockStateId {
        if args.direction == BlockDirection::Down {
            return args.state_id;
        }
        let wall_props = WallProperties::from_state_id(args.state_id);
        let updated = args.direction.to_horizontal_facing();
        // Only the updated side looks at its neighbor, the others keep their connection.
        compute_wall_state(wall_props, args.world, args.block, args.position, |side| {
            if updated == Some(side) {
                let neighbor = args.neighbor_state_id;
                return is_connected(args.block, side, neighbor.to_block(), neighbor.to_state());
            }
            match side {
                HorizontalFacing::North => wall_props.north != NorthWall::None,
                HorizontalFacing::South => wall_props.south != SouthWall::None,
                HorizontalFacing::East => wall_props.east != EastWall::None,
                HorizontalFacing::West => wall_props.west != WestWall::None,
            }
        })
    }

    fn is_pathfindable(&self, _state: &BlockState, _computation_type: PathComputationType) -> bool {
        false
    }
}

/// Vanilla `WallBlock.updateShape` with the connections already known.
fn compute_wall_state(
    mut wall_props: WallProperties,
    world: &World,
    block: &Block,
    block_pos: &BlockPos,
    connects: impl Fn(HorizontalFacing) -> bool,
) -> BlockStateId {
    let (block_above, block_above_state) = world.get_block_and_state(&block_pos.up());
    let above_is_full = if block_above.has_tag(&tag::Block::MINECRAFT_WALL_SIDE_SHAPE_OVERRIDE) {
        let mut outline = block_above_state.get_block_outline_shapes();
        let full = BoundingBox::full_block();
        outline
            .next()
            .is_some_and(|shape| shape.min == full.min && shape.max == full.max)
            && outline.next().is_none()
    } else {
        block_above_state.is_full_cube()
    };

    for direction in HorizontalFacing::all() {
        let shape = if connects(direction) {
            let raise = if above_is_full {
                true
            } else if block_above.has_tag(&tag::Block::MINECRAFT_WALLS) {
                let other_props = WallProperties::from_state_id(block_above_state.id);
                match direction {
                    HorizontalFacing::North => other_props.north != NorthWall::None,
                    HorizontalFacing::South => other_props.south != SouthWall::None,
                    HorizontalFacing::East => other_props.east != EastWall::None,
                    HorizontalFacing::West => other_props.west != WestWall::None,
                }
            } else if block_above.has_tag(&tag::Block::C_GLASS_PANES)
                || block_above.has_tag(&tag::Block::MINECRAFT_FENCES)
                || block_above.has_tag(&tag::Block::MINECRAFT_BARS)
            {
                let other_props = FenceLikeProperties::from_state_id(block_above_state.id);
                match direction {
                    HorizontalFacing::North => other_props.north,
                    HorizontalFacing::South => other_props.south,
                    HorizontalFacing::East => other_props.east,
                    HorizontalFacing::West => other_props.west,
                }
            } else if block_above.has_tag(&tag::Block::MINECRAFT_FENCE_GATES) {
                let other_props = FenceGateProperties::from_state_id(block_above_state.id);
                // gate is perp to connected direction
                let perpendicular_gate = direction == other_props.facing.rotate_clockwise()
                    || direction == other_props.facing.rotate_counter_clockwise();

                perpendicular_gate && !other_props.open
            } else {
                false
            };
            if raise {
                WallShape::Tall
            } else {
                WallShape::Low
            }
        } else {
            WallShape::None
        };

        match direction {
            HorizontalFacing::North => wall_props.north = shape.into(),
            HorizontalFacing::South => wall_props.south = shape.into(),
            HorizontalFacing::East => wall_props.east = shape.into(),
            HorizontalFacing::West => wall_props.west = shape.into(),
        }
    }

    let connected_north_south = wall_props.north != NorthWall::None
        && wall_props.south != SouthWall::None
        && wall_props.east == EastWall::None
        && wall_props.west == WestWall::None;
    let connected_east_west = wall_props.north == NorthWall::None
        && wall_props.south == SouthWall::None
        && wall_props.east != EastWall::None
        && wall_props.west != WestWall::None;
    let cross = wall_props.north != NorthWall::None
        && wall_props.south != SouthWall::None
        && wall_props.east != EastWall::None
        && wall_props.west != WestWall::None;
    let has_high_wall = wall_props.north == NorthWall::Tall
        || wall_props.south == SouthWall::Tall
        || wall_props.east == EastWall::Tall
        || wall_props.west == WestWall::Tall;

    wall_props.up = if !(cross || connected_north_south || connected_east_west)
        || (block_above.has_tag(&tag::Block::MINECRAFT_WALL_POST_OVERRIDE) && !has_high_wall)
    {
        true
    } else if block_above.has_tag(&tag::Block::MINECRAFT_WALLS) {
        let other_props = WallProperties::from_state_id(block_above_state.id);
        other_props.up
    } else if block_above.has_tag(&tag::Block::MINECRAFT_FENCE_GATES) {
        let other_props = FenceGateProperties::from_state_id(block_above_state.id);
        if other_props.open {
            false
        } else {
            match other_props.facing {
                HorizontalFacing::East | HorizontalFacing::West => connected_east_west,
                HorizontalFacing::South | HorizontalFacing::North => connected_north_south,
            }
        }
    } else {
        false
    };
    wall_props.to_state_id(block)
}

fn is_connected(
    block: &Block,
    direction: HorizontalFacing,
    other_block: &Block,
    other_block_state: &BlockState,
) -> bool {
    let not_exception = !is_exception_for_connection(other_block);
    let mut connected = other_block == block
        || (not_exception
            && ((other_block_state.is_solid() && other_block_state.is_full_cube())
                || other_block_state.is_side_solid(BlockDirection::from_cardinal_direction(
                    direction.opposite(),
                ))))
        || other_block.has_tag(&tag::Block::MINECRAFT_WALLS)
        || other_block.has_tag(&tag::Block::MINECRAFT_BARS)
        || other_block.has_tag(&tag::Block::C_GLASS_PANES);

    // fence gates do not pass is_side_solid check
    if !connected && other_block.has_tag(&tag::Block::MINECRAFT_FENCE_GATES) {
        let fence_props = FenceGateProperties::from_state_id(other_block_state.id);
        if fence_props.facing == direction.rotate_clockwise()
            || fence_props.facing == direction.rotate_counter_clockwise()
        {
            connected = true;
        }
    }
    connected
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum WallShape {
    None,
    Low,
    Tall,
}

impl From<WallShape> for NorthWall {
    fn from(value: WallShape) -> Self {
        match value {
            WallShape::None => Self::None,
            WallShape::Low => Self::Low,
            WallShape::Tall => Self::Tall,
        }
    }
}

impl From<WallShape> for SouthWall {
    fn from(value: WallShape) -> Self {
        match value {
            WallShape::None => Self::None,
            WallShape::Low => Self::Low,
            WallShape::Tall => Self::Tall,
        }
    }
}

impl From<WallShape> for EastWall {
    fn from(value: WallShape) -> Self {
        match value {
            WallShape::None => Self::None,
            WallShape::Low => Self::Low,
            WallShape::Tall => Self::Tall,
        }
    }
}

impl From<WallShape> for WestWall {
    fn from(value: WallShape) -> Self {
        match value {
            WallShape::None => Self::None,
            WallShape::Low => Self::Low,
            WallShape::Tall => Self::Tall,
        }
    }
}
