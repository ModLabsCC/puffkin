use crate::entity::player::Player;
use puffkin_inventory::screen_handler::DragResult;
use puffkin_macros::{Event, cancellable};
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

    /// The ID of the plugin menu that is dragged in, if it is one.
    pub menu: Option<u64>,

    /// What this step does to the slots and the cursor. Only the last step of a drag does something.
    pub result: Option<DragResult>,
}

impl InventoryDragEvent {
    #[must_use]
    pub const fn new(
        player: Arc<Player>,
        button: i8,
        menu: Option<u64>,
        result: Option<DragResult>,
    ) -> Self {
        Self {
            player,
            button,
            menu,
            result,
            cancelled: false,
        }
    }
}
