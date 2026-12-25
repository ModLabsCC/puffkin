//! Rules that falling block entities share with the blocks.

use puffkin_data::world::WorldEvent;
use puffkin_data::{
    Block, BlockDirection, BlockId, BlockState,
    fluid::Fluid,
    tag::{self, Taggable},
};
use puffkin_util::math::position::BlockPos;
use puffkin_world::world::BlockAccessor;

#[must_use]
pub fn can_fall_through(state: &BlockState, block: &Block) -> bool {
    // Vanilla also checks liquid(), but only water, lava and bubble columns set it and
    // those are replaceable. is_liquid() would also match waterlogged blocks.
    state.is_air() || block.has_tag(&tag::Block::MINECRAFT_FIRE) || state.replaceable()
}

#[must_use]
pub fn can_solidify(state: &BlockState) -> bool {
    Fluid::of_block_state(state.id).has_tag(&tag::Fluid::MINECRAFT_WATER)
}

#[must_use]
pub fn touches_liquid(world: &dyn BlockAccessor, pos: &BlockPos) -> bool {
    let current = world.get_block_state(pos);
    for dir in BlockDirection::all() {
        if dir == BlockDirection::Down && !can_solidify(current) {
            continue;
        }
        let neighbor = world.get_block_state(&pos.offset(dir.to_offset()));
        if can_solidify(neighbor) && !neighbor.is_side_solid(dir.opposite()) {
            return true;
        }
    }
    false
}

#[must_use]
pub fn should_solidify(world: &dyn BlockAccessor, pos: &BlockPos, replaced: &BlockState) -> bool {
    can_solidify(replaced) || touches_liquid(world, pos)
}

/// Vanilla `ConcretePowderBlock.concrete`: the block a powder hardens into.
#[must_use]
pub fn concrete_of(block: &Block) -> Option<&'static Block> {
    if !block.has_tag(&tag::Block::MINECRAFT_CONCRETE_POWDERS) {
        return None;
    }
    Block::from_name(block.name.strip_suffix("_powder")?)
}

#[must_use]
pub const fn stalactite_landing_sound(block: &Block) -> Option<WorldEvent> {
    match block.id {
        BlockId::POINTED_DRIPSTONE => Some(WorldEvent::SoundPointedDripstoneLand),
        BlockId::SULFUR_SPIKE => Some(WorldEvent::SoundSulfurSpikeLand),
        BlockId::ICICLE => Some(WorldEvent::SoundIcicleLand),
        _ => None,
    }
}
