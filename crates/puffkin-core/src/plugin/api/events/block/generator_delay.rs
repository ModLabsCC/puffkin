use std::sync::Arc;

use puffkin_macros::Event;
use puffkin_util::math::position::BlockPos;

use crate::world::World;

/// An event that occurs after lava made cobblestone, stone or basalt, and decides how long the
/// next block in the same place takes.
#[derive(Event, Clone)]
pub struct GeneratorDelayEvent {
    pub world: Arc<World>,

    pub block_pos: BlockPos,

    /// Ticks from this block to the next one, at first those of the world. With 0, lava decides as
    /// in vanilla.
    pub ticks: u32,
}

impl GeneratorDelayEvent {
    #[must_use]
    pub const fn new(world: Arc<World>, block_pos: BlockPos, ticks: u32) -> Self {
        Self {
            world,
            block_pos,
            ticks,
        }
    }
}
