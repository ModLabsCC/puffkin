use std::sync::Arc;

use puffkin_data::item_stack::ItemStack;
use puffkin_macros::{Event, cancellable};
use puffkin_util::math::position::BlockPos;

use crate::world::World;

/// An event that occurs when a furnace starts smelting an item.
#[cancellable]
#[derive(Event, Clone)]
pub struct FurnaceStartSmeltEvent {
    pub world: Arc<World>,

    /// The position of the furnace block.
    pub block_pos: BlockPos,

    /// The stack that one item is smelted of.
    pub source: ItemStack,

    /// Total cooking time required in ticks.
    pub cooking_time: u32,
}

impl FurnaceStartSmeltEvent {
    #[must_use]
    pub const fn new(
        world: Arc<World>,
        block_pos: BlockPos,
        source: ItemStack,
        cooking_time: u32,
    ) -> Self {
        Self {
            world,
            block_pos,
            source,
            cooking_time,
            cancelled: false,
        }
    }
}
