use std::sync::Arc;

use puffkin_data::item_stack::ItemStack;
use puffkin_macros::{Event, cancellable};
use puffkin_util::math::position::BlockPos;

use crate::world::World;

/// An event that occurs when an item is moved between inventories.
#[cancellable]
#[derive(Event, Clone)]
pub struct InventoryMoveItemEvent {
    pub world: Arc<World>,

    /// The source inventory position.
    pub source_pos: BlockPos,

    /// The destination inventory position.
    pub target_pos: BlockPos,

    /// What is moved.
    pub item: ItemStack,
}

impl InventoryMoveItemEvent {
    #[must_use]
    pub const fn new(
        world: Arc<World>,
        source_pos: BlockPos,
        target_pos: BlockPos,
        item: ItemStack,
    ) -> Self {
        Self {
            world,
            source_pos,
            target_pos,
            item,
            cancelled: false,
        }
    }
}
