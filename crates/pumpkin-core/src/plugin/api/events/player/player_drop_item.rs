use crate::entity::{item::ItemEntity, player::Player};
use pumpkin_macros::{Event, cancellable};
use std::sync::Arc;

/// An event that occurs when a player drops an item.
#[cancellable]
#[derive(Event, Clone)]
pub struct PlayerDropItemEvent {
    /// The player dropping the item.
    pub player: Arc<Player>,

    /// The registry name of the dropped item.
    pub item_name: String,

    /// The stack count of dropped items.
    pub count: u8,

    /// The dropped item, which is not in the world yet.
    pub item: Arc<ItemEntity>,
}

impl PlayerDropItemEvent {
    #[must_use]
    pub const fn new(
        player: Arc<Player>,
        item_name: String,
        count: u8,
        item: Arc<ItemEntity>,
    ) -> Self {
        Self {
            player,
            item_name,
            count,
            item,
            cancelled: false,
        }
    }
}
