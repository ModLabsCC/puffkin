use std::sync::Arc;

use puffkin_macros::{Event, cancellable};
use puffkin_util::math::position::BlockPos;

use crate::world::World;

/// An event that occurs when a hopper searches for a container inventory.
#[cancellable]
#[derive(Event, Clone)]
pub struct HopperInventorySearchEvent {
    pub world: Arc<World>,

    /// The block position of the hopper.
    pub block_pos: BlockPos,

    /// The target search position.
    pub search_pos: BlockPos,
}

impl HopperInventorySearchEvent {
    #[must_use]
    pub const fn new(world: Arc<World>, block_pos: BlockPos, search_pos: BlockPos) -> Self {
        Self {
            world,
            block_pos,
            search_pos,
            cancelled: false,
        }
    }
}
