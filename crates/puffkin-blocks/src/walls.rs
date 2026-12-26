use puffkin_core::block::{
    BlockBehaviour, GetStateForNeighborUpdateArgs, OnPlaceArgs, PathComputationType,
    is_exception_for_connection,
};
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
use puffkin_world::world::BlockAccessor;

type FenceGateProperties = puffkin_data::block_properties::OakFenceGateLikeProperties;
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
            is_connected(side, block, state)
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
        compute_wall_state(wall_props, args.level, args.block, args.position, |side| {
            if updated == Some(side) {
                let neighbor = args.neighbor_state_id;
                return is_connected(side, neighbor.to_block(), neighbor.to_state());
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
    world: &dyn BlockAccessor,
    block: &Block,
    block_pos: &BlockPos,
    connects: impl Fn(HorizontalFacing) -> bool,
) -> BlockStateId {
    let (block_above, state_above) = world.get_block_and_state(&block_pos.up());
    let is_covered = |area: &BoundingBox| {
        if block_above.has_tag(&tag::Block::MINECRAFT_WALL_SIDE_SHAPE_OVERRIDE) {
            let shapes = state_above.get_block_outline_shapes();
            BlockState::shapes_cover_face_area(shapes, BlockDirection::Down, area)
        } else {
            let shapes = state_above.get_block_collision_shapes();
            BlockState::shapes_cover_face_area(shapes, BlockDirection::Down, area)
        }
    };

    for direction in HorizontalFacing::all() {
        let shape = if !connects(direction) {
            WallShape::None
        } else if is_covered(&side_test_shape(direction)) {
            WallShape::Tall
        } else {
            WallShape::Low
        };
        match direction {
            HorizontalFacing::North => wall_props.north = shape.into(),
            HorizontalFacing::South => wall_props.south = shape.into(),
            HorizontalFacing::East => wall_props.east = shape.into(),
            HorizontalFacing::West => wall_props.west = shape.into(),
        }
    }

    wall_props.up = should_raise_post(wall_props, block_above, state_above)
        .unwrap_or_else(|| is_covered(&TEST_SHAPE_POST));
    wall_props.to_state_id(block)
}

/// Vanilla `WallBlock.TEST_SHAPE_POST`.
const TEST_SHAPE_POST: BoundingBox =
    BoundingBox::new_array([7.0 / 16.0, 0.0, 7.0 / 16.0], [9.0 / 16.0, 1.0, 9.0 / 16.0]);

/// Vanilla `WallBlock.TEST_SHAPES_WALL`: the post and what connects it to one side.
const fn side_test_shape(side: HorizontalFacing) -> BoundingBox {
    let mut shape = TEST_SHAPE_POST;
    match side {
        HorizontalFacing::North => shape.min.z = 0.0,
        HorizontalFacing::South => shape.max.z = 1.0,
        HorizontalFacing::West => shape.min.x = 0.0,
        HorizontalFacing::East => shape.max.x = 1.0,
    }
    shape
}

/// Vanilla `WallBlock.shouldRaisePost`, or `None` when only the shape of the block above decides.
fn should_raise_post(
    wall_props: WallProperties,
    block_above: &Block,
    state_above: &BlockState,
) -> Option<bool> {
    if block_above.has_tag(&tag::Block::MINECRAFT_WALLS)
        && WallProperties::from_state_id(state_above.id).up
    {
        return Some(true);
    }
    let north_none = wall_props.north == NorthWall::None;
    let south_none = wall_props.south == SouthWall::None;
    let east_none = wall_props.east == EastWall::None;
    let west_none = wall_props.west == WestWall::None;
    let has_corner = north_none && south_none && west_none && east_none
        || north_none != south_none
        || west_none != east_none;
    if has_corner {
        return Some(true);
    }
    let has_high_wall = wall_props.north == NorthWall::Tall && wall_props.south == SouthWall::Tall
        || wall_props.east == EastWall::Tall && wall_props.west == WestWall::Tall;
    if has_high_wall {
        return Some(false);
    }
    block_above
        .has_tag(&tag::Block::MINECRAFT_WALL_POST_OVERRIDE)
        .then_some(true)
}

fn is_connected(
    direction: HorizontalFacing,
    other_block: &Block,
    other_block_state: &BlockState,
) -> bool {
    let mut connected = other_block.has_tag(&tag::Block::MINECRAFT_WALLS)
        || !is_exception_for_connection(other_block)
            && other_block_state.is_side_solid(BlockDirection::from_cardinal_direction(
                direction.opposite(),
            ))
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
