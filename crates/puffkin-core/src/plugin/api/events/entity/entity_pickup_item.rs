use puffkin_macros::{Event, cancellable};
use uuid::Uuid;

/// An event that occurs when an entity picks up an item stack.
#[cancellable]
#[derive(Event, Clone)]
pub struct EntityPickupItemEvent {
    /// The ID of the picking entity.
    pub entity_id: i32,

    /// The registry name of the item.
    pub item_name: String,

    /// The count of items picked up.
    pub count: u8,

    /// The picked up entity.
    pub item: Uuid,
}

impl EntityPickupItemEvent {
    #[must_use]
    pub const fn new(entity_id: i32, item_name: String, count: u8, item: Uuid) -> Self {
        Self {
            entity_id,
            item_name,
            count,
            item,
            cancelled: false,
        }
    }
}
