use std::sync::Arc;

use puffkin_data::item_stack::ItemStack;
use puffkin_macros::{Event, cancellable};
use puffkin_util::math::position::BlockPos;

use crate::world::World;

/// An event that occurs when a container (like a hopper) picks up an item entity.
#[cancellable]
#[derive(Event, Clone)]
pub struct InventoryPickupItemEvent {
    pub world: Arc<World>,

    /// The block position of the container.
    pub block_pos: BlockPos,

    /// The entity ID of the picked up item.
    pub item_entity_id: i32,

    /// The whole stack on the ground.
    pub item: ItemStack,
}

impl InventoryPickupItemEvent {
    #[must_use]
    pub const fn new(
        world: Arc<World>,
        block_pos: BlockPos,
        item_entity_id: i32,
        item: ItemStack,
    ) -> Self {
        Self {
            world,
            block_pos,
            item_entity_id,
            item,
            cancelled: false,
        }
    }
}
