use puffkin_macros::{Event, cancellable};
use std::sync::Arc;

use crate::entity::player::{Player, TransferArrival, TransferWay};

use super::PlayerEvent;

/// A request to transfer a player to another server.
#[cancellable]
#[derive(Event, Clone)]
pub struct PlayerTransferEvent {
    pub player: Arc<Player>,
    pub host: String,
    pub port: u16,
}

impl PlayerTransferEvent {
    /// Creates a transfer request that handlers can cancel or redirect.
    pub const fn new(player: Arc<Player>, host: String, port: u16) -> Self {
        Self {
            player,
            host,
            port,
            cancelled: false,
        }
    }
}

impl PlayerEvent for PlayerTransferEvent {
    fn get_player(&self) -> &Arc<Player> {
        &self.player
    }
}

/// Another server is ready for a player who keeps their connection. They leave once all handlers
/// are done, so a blocking handler can hold them for a moment, such as until the screen is black.
///
/// It does not happen for players who connect to the other server again.
#[cancellable]
#[derive(Event, Clone)]
pub struct PlayerTransferReadyEvent {
    pub player: Arc<Player>,
    pub host: String,
    pub port: u16,
    /// What the other server expects. It can still become a more noticeable one, for example if the
    /// player dies meanwhile.
    pub way: TransferWay,
    /// For the plugins of the other server.
    pub data: Vec<u8>,
}

impl PlayerTransferReadyEvent {
    pub const fn new(
        player: Arc<Player>,
        host: String,
        port: u16,
        way: TransferWay,
        data: Vec<u8>,
    ) -> Self {
        Self {
            player,
            host,
            port,
            way,
            data,
            cancelled: false,
        }
    }
}

impl PlayerEvent for PlayerTransferReadyEvent {
    fn get_player(&self) -> &Arc<Player> {
        &self.player
    }
}

/// A player from another server, or one who did not get there and is back, sees the world and the
/// chunks around them.
#[derive(Event, Clone)]
pub struct PlayerTransferArriveEvent {
    pub player: Arc<Player>,
    pub arrival: TransferArrival,
}

impl PlayerEvent for PlayerTransferArriveEvent {
    fn get_player(&self) -> &Arc<Player> {
        &self.player
    }
}
