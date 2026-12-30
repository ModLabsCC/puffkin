use std::sync::Arc;

use puffkin_data::item_stack::ItemStack;
use puffkin_macros::{Event, cancellable};
use puffkin_util::math::position::BlockPos;

use crate::world::World;

/// An event that occurs when an item is consumed as fuel in a furnace.
#[cancellable]
#[derive(Event, Clone)]
pub struct FurnaceBurnEvent {
    pub world: Arc<World>,

    /// The position of the furnace block.
    pub block_pos: BlockPos,

    /// The stack that one item is burned of.
    pub fuel: ItemStack,

    /// The burn time in ticks.
    pub burn_time: u32,
}

impl FurnaceBurnEvent {
    #[must_use]
    pub const fn new(
        world: Arc<World>,
        block_pos: BlockPos,
        fuel: ItemStack,
        burn_time: u32,
    ) -> Self {
        Self {
            world,
            block_pos,
            fuel,
            burn_time,
            cancelled: false,
        }
    }
}
