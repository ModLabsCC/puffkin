use puffkin_data::item_stack::ItemStack;
use puffkin_macros::{Event, cancellable};
use puffkin_util::math::position::BlockPos;
use std::sync::Arc;

use crate::world::World;

/// An event that occurs when a brewing stand starts brewing.
#[cancellable]
#[derive(Event, Clone)]
pub struct BrewingStartEvent {
    pub block_pos: BlockPos,
    pub world: Arc<World>,
    pub brewing_time: i32,

    /// What is in the three slots for bottles.
    pub bottles: [ItemStack; 3],

    /// The stack that one item is used of.
    pub ingredient: ItemStack,
}

impl BrewingStartEvent {
    #[must_use]
    pub const fn new(
        block_pos: BlockPos,
        world: Arc<World>,
        brewing_time: i32,
        bottles: [ItemStack; 3],
        ingredient: ItemStack,
    ) -> Self {
        Self {
            block_pos,
            world,
            brewing_time,
            bottles,
            ingredient,
            cancelled: false,
        }
    }
}
