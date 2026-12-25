//! Turtle egg rules that turtles share with the block.

use puffkin_data::tag;
use puffkin_data::tag::Taggable;
use puffkin_util::math::position::BlockPos;
use puffkin_world::world::BlockAccessor;

pub const MIN_EGGS: u8 = 1;

pub const MAX_EGGS: u8 = 4;

#[must_use]
pub fn is_sand(world: &dyn BlockAccessor, pos: &BlockPos) -> bool {
    world.get_block(pos).has_tag(&tag::Block::MINECRAFT_SAND)
}

#[must_use]
pub fn on_sand(world: &dyn BlockAccessor, pos: &BlockPos) -> bool {
    is_sand(world, &pos.down())
}
