use std::sync::Arc;

use puffkin_data::Block;
use puffkin_data::BlockStateId;
use puffkin_macros::{Event, cancellable};
use puffkin_util::math::position::BlockPos;

use crate::world::World;

use super::BlockEvent;

/// An event that occurs right before a plant grows by itself.
///
/// - Crops, nether wart, stems, berry bushes, cocoa, hanging propagules and vines that get another
///   side change in their place. So does a chorus flower that stops growing.
/// - Bamboo, cactus, sugar cane, kelp, chorus and the vines of caves and the Nether get longer: the
///   event is about the free place where the new block comes, as it is for the flower of a cactus
///   and the fruit of a stem. The invisible age that sugar cane and cactus count up to get there
///   has no event.
/// - If it's cancelled, the plant stays as it is and tries again later.
///
/// Other events are for bone meal ([`BlockFertilizeEvent`](super::BlockFertilizeEvent)), for
/// trees and huge mushrooms (`StructureGrowEvent`), and for what comes up at another place, like
/// mushrooms, vines and grass ([`BlockSpreadEvent`](super::BlockSpreadEvent)).
#[cancellable]
#[derive(Event, Clone)]
pub struct BlockGrowEvent {
    /// The world where growth is happening.
    pub world: Arc<World>,

    /// The block at `block_pos` before growth, which is air or water for a plant that gets longer.
    pub old_block: &'static Block,

    /// The original block state id.
    pub old_state_id: BlockStateId,

    /// The new block targeted by growth.
    pub new_block: &'static Block,

    /// The new block state id to apply.
    pub new_state_id: BlockStateId,

    /// Where the new block comes.
    pub block_pos: BlockPos,
}

impl BlockGrowEvent {
    /// Creates a new `BlockGrowEvent`.
    ///
    /// # Arguments
    /// - `world`: The world where the growth is happening.
    /// - `old_block`: The original block before growth.
    /// - `old_state_id`: The original block state id.
    /// - `new_block`: The new block targeted by the growth.
    /// - `new_state_id`: The new block state id that will be applied if not cancelled.
    /// - `block_pos`: The block position where growth is happening.
    ///
    /// # Returns
    /// A new `BlockGrowEvent`.
    #[must_use]
    pub const fn new(
        world: Arc<World>,
        old_block: &'static Block,
        old_state_id: BlockStateId,
        new_block: &'static Block,
        new_state_id: BlockStateId,
        block_pos: BlockPos,
    ) -> Self {
        Self {
            world,
            old_block,
            old_state_id,
            new_block,
            new_state_id,
            block_pos,
            cancelled: false,
        }
    }
}

impl BlockEvent for BlockGrowEvent {
    fn get_block(&self) -> &Block {
        self.old_block
    }
}
