use std::sync::Arc;

use crate::{entity::player::Player, world::World};
use puffkin_data::screen::WindowType;
use puffkin_macros::Event;
use puffkin_util::math::position::BlockPos;

use super::PlayerEvent;

/// Event that is triggered when a player closes an inventory.
#[derive(Event, Clone)]
pub struct InventoryCloseEvent {
    /// The player who closed the inventory.
    pub player: Arc<Player>,

    /// The world in which the inventory was open.
    pub world: Arc<World>,

    /// The block of the inventory, if it is one.
    pub block_pos: Option<BlockPos>,

    /// The window type of the inventory that was closed.
    pub window_type: Option<WindowType>,

    /// The ID of the plugin menu that was closed, if it was one.
    pub menu: Option<u64>,
}

impl InventoryCloseEvent {
    /// Creates a new instance of `InventoryCloseEvent`.
    ///
    /// # Arguments
    ///
    /// - `player`: A reference-counted pointer to the player who triggered the event.
    /// - `world`: The world in which the inventory was open.
    /// - `block_pos`: The block of the inventory, if it is one.
    /// - `window_type`: The window type of the inventory.
    /// - `menu`: The ID of the plugin menu, if it is one.
    ///
    /// # Returns
    ///
    /// A new `InventoryCloseEvent` instance with the specified data.
    pub const fn new(
        player: Arc<Player>,
        world: Arc<World>,
        block_pos: Option<BlockPos>,
        window_type: Option<WindowType>,
        menu: Option<u64>,
    ) -> Self {
        Self {
            player,
            world,
            block_pos,
            window_type,
            menu,
        }
    }
}

impl PlayerEvent for InventoryCloseEvent {
    fn get_player(&self) -> &Arc<Player> {
        &self.player
    }
}
