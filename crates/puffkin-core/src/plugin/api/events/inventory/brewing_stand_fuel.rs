use std::sync::Arc;

use puffkin_data::item_stack::ItemStack;
use puffkin_macros::{Event, cancellable};
use puffkin_util::math::position::BlockPos;

use crate::world::World;

/// An event that occurs when fuel is refilled or consumed in a brewing stand.
#[cancellable]
#[derive(Event, Clone)]
pub struct BrewingStandFuelEvent {
    pub world: Arc<World>,

    /// The block position of the brewing stand.
    pub block_pos: BlockPos,

    /// The stack that one item is used of.
    pub fuel: ItemStack,

    /// The fuel power amount.
    pub fuel_power: u16,
}

impl BrewingStandFuelEvent {
    #[must_use]
    pub const fn new(
        world: Arc<World>,
        block_pos: BlockPos,
        fuel: ItemStack,
        fuel_power: u16,
    ) -> Self {
        Self {
            world,
            block_pos,
            fuel,
            fuel_power,
            cancelled: false,
        }
    }
}
