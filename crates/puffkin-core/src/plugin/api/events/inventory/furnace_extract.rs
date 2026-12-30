use crate::entity::player::Player;
use puffkin_data::item_stack::ItemStack;
use puffkin_macros::Event;
use puffkin_util::math::position::BlockPos;
use std::sync::Arc;

/// An event that occurs when a player extracts items from a furnace output slot.
#[derive(Event, Clone)]
pub struct FurnaceExtractEvent {
    /// The player taking the item.
    pub player: Arc<Player>,

    /// The position of the furnace block.
    pub block_pos: BlockPos,

    /// The extracted items.
    pub item: ItemStack,

    /// The experience gained from extracting.
    pub exp_gained: f32,
}

impl FurnaceExtractEvent {
    #[must_use]
    pub const fn new(
        player: Arc<Player>,
        block_pos: BlockPos,
        item: ItemStack,
        exp_gained: f32,
    ) -> Self {
        Self {
            player,
            block_pos,
            item,
            exp_gained,
        }
    }
}
