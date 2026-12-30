use std::sync::Arc;

use puffkin_data::item_stack::ItemStack;
use puffkin_macros::{Event, cancellable};
use puffkin_util::math::position::BlockPos;

use crate::world::World;

/// An event that occurs when a brewing stand finishes brewing potion(s).
#[cancellable]
#[derive(Event, Clone)]
pub struct BrewEvent {
    pub world: Arc<World>,

    /// The block position of the brewing stand.
    pub block_pos: BlockPos,

    /// The remaining fuel power.
    pub fuel_level: u8,

    /// The stack that one item is used of.
    pub ingredient: ItemStack,

    /// What is in the three slots for bottles.
    pub bottles: [ItemStack; 3],

    /// What is in these slots afterwards. A bottle that the ingredient does nothing to stays as it is.
    pub results: [ItemStack; 3],
}

impl BrewEvent {
    #[must_use]
    pub const fn new(
        world: Arc<World>,
        block_pos: BlockPos,
        fuel_level: u8,
        ingredient: ItemStack,
        bottles: [ItemStack; 3],
        results: [ItemStack; 3],
    ) -> Self {
        Self {
            world,
            block_pos,
            fuel_level,
            ingredient,
            bottles,
            results,
            cancelled: false,
        }
    }
}
