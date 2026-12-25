//! Rail rules that minecarts share with the blocks.

use puffkin_data::block_properties::{
    BlockProperties, PoweredRailLikeProperties, RailLikeProperties, RailShape, RailShapeStraight,
};
use puffkin_data::tag::Taggable;
use puffkin_data::{Block, BlockStateId, tag};

/// Vanilla `BaseRailBlock.isRail` + `getShapeProperty`: the shape, `None` for a non-rail.
#[must_use]
pub fn rail_shape(block: &Block, state_id: BlockStateId) -> Option<RailShape> {
    if !block.has_tag(&tag::Block::MINECRAFT_RAILS) {
        return None;
    }
    if RailLikeProperties::handles_block_id(block.id) {
        return Some(RailLikeProperties::from_state_id(state_id).shape);
    }
    // `isRail` also wants a `BaseRailBlock`: a datapack can tag other blocks as `#rails`.
    PoweredRailLikeProperties::handles_block_id(block.id).then(|| {
        PoweredRailLikeProperties::from_state_id(state_id)
            .shape
            .as_shape()
    })
}

/// Vanilla `getRailShape` of `MinecartItem` and `MinecartDispenseItemBehavior`: the shape of
/// any `#rails` block, north-south for one that isn't a `BaseRailBlock`.
#[must_use]
pub fn rails_tag_shape(block: &Block, state_id: BlockStateId) -> Option<RailShape> {
    block
        .has_tag(&tag::Block::MINECRAFT_RAILS)
        .then(|| rail_shape(block, state_id).unwrap_or(RailShape::NorthSouth))
}

pub trait StraightRailShapeExt {
    fn as_shape(&self) -> RailShape;
}

impl StraightRailShapeExt for RailShapeStraight {
    fn as_shape(&self) -> RailShape {
        match self {
            Self::NorthSouth => RailShape::NorthSouth,
            Self::EastWest => RailShape::EastWest,
            Self::AscendingNorth => RailShape::AscendingNorth,
            Self::AscendingSouth => RailShape::AscendingSouth,
            Self::AscendingEast => RailShape::AscendingEast,
            Self::AscendingWest => RailShape::AscendingWest,
        }
    }
}
