use crate::entity::player::Player;
use pumpkin_macros::{Event, cancellable};
use std::sync::Arc;

/// An event that occurs when a player drags items across inventory slots.
#[cancellable]
#[derive(Event, Clone)]
pub struct InventoryDragEvent {
    /// The player dragging items.
    pub player: Arc<Player>,

    /// The packet's button: the lower two bits are the step (2 ends the drag), the others the
    /// mouse button (0 left, 1 right, 2 middle).
    pub button: i8,
}

impl InventoryDragEvent {
    #[must_use]
    pub const fn new(player: Arc<Player>, button: i8) -> Self {
        Self {
            player,
            button,
            cancelled: false,
        }
    }
}
