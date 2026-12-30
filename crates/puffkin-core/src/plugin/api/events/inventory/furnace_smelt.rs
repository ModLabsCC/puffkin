use std::sync::Arc;

use puffkin_data::item_stack::ItemStack;
use puffkin_macros::{Event, cancellable};
use puffkin_util::math::position::BlockPos;

use crate::world::World;

/// An event that occurs when a furnace smelts an item.
#[cancellable]
#[derive(Event, Clone)]
pub struct FurnaceSmeltEvent {
    pub world: Arc<World>,

    /// The position of the furnace block.
    pub block_pos: BlockPos,

    /// The stack that one item is smelted of.
    pub source: ItemStack,

    /// What comes out. Empty for nothing.
    pub result: ItemStack,
}

impl FurnaceSmeltEvent {
    #[must_use]
    pub const fn new(
        world: Arc<World>,
        block_pos: BlockPos,
        source: ItemStack,
        result: ItemStack,
    ) -> Self {
        Self {
            world,
            block_pos,
            source,
            result,
            cancelled: false,
        }
    }
}
