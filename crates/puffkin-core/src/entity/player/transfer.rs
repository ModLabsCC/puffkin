use std::num::NonZeroI32;
use std::sync::{Arc, PoisonError, atomic::Ordering};

use puffkin_util::text::TextComponent;
use serde::{Deserialize, Serialize};
use tracing::{debug, info};

use super::Player;
use crate::net::java::seamless_transfer::{self, Leaving, NotSent};
use crate::plugin::events::player::PlayerTransferEvent;
use crate::server::Server;

/// How many chunks around a player have to be there before they count as arrived.
const ARRIVAL_CHUNK_RADIUS: i32 = 3;

/// How a player gets to another server, from the least noticeable way to the most.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TransferWay {
    /// The client keeps its world. No screen of the game shows up.
    SameWorld,
    /// The client loads a new world, with a loading screen for a moment.
    NewWorld,
    /// The client goes through the configuration phase again, with the connection it has.
    Configuration,
    /// The client connects to the other server, like on every join.
    NewConnection,
}

/// Why a player is still here.
#[derive(Clone, Debug)]
pub enum TransferError {
    /// A plugin did not let them go.
    Cancelled,
    /// The other server does not want them, or not now, and says why.
    Refused(TextComponent),
    /// They disconnected, are on their way already or have too much data.
    Failed,
}

/// Where to send a player and what goes along, for [`Player::transfer_with`].
#[derive(Clone, Debug)]
pub struct TransferRequest {
    pub host: String,
    pub port: u16,
    /// For the plugins of the other server, up to 64 KiB, see [`TransferArrival`]. Only a player who
    /// keeps their connection can take it along, and not if a proxy switches the server.
    pub data: Vec<u8>,
    /// Whether the client connects again even if it could keep its connection.
    pub new_connection: bool,
}

/// How a player came from another server with the connection they already had.
#[derive(Clone, Debug)]
pub struct TransferArrival {
    pub way: TransferWay,
    /// What the plugins of the other server gave them.
    pub data: Vec<u8>,
    /// Whether they left this server and are back because they did not get to the other one.
    pub came_back: bool,
}

impl Player {
    /// Sends the player to another server and waits until they leave or it is clear that they stay.
    pub async fn transfer_with(
        self: &Arc<Self>,
        request: TransferRequest,
    ) -> Result<TransferWay, TransferError> {
        if self.client.closed() {
            return Err(TransferError::Failed);
        }
        let server = (self.world().server.upgrade()).ok_or(TransferError::Failed)?;
        let event = PlayerTransferEvent::new(self.clone(), request.host, request.port);
        let event = server.plugin_manager.fire(&server, event).await;
        if event.cancelled {
            return Err(TransferError::Cancelled);
        }

        let PlayerTransferEvent { host, port, .. } = event;
        let client = self.client.java().filter(|client| {
            !request.new_connection && seamless_transfer::is_possible(&server, client)
        });
        let Some(client) = client else {
            return self.connect_to(&host, port).await;
        };
        if client.transferring.swap(true, Ordering::AcqRel) {
            return Err(TransferError::Failed);
        }
        self.leave_for(&server, &host, port, request.data).await
    }

    /// Sends the player with the connection they have, or with a transfer packet if that is not
    /// possible after all. `transferring` has to be set.
    pub(super) async fn leave_for(
        self: &Arc<Self>,
        server: &Arc<Server>,
        host: &str,
        port: u16,
        data: Vec<u8>,
    ) -> Result<TransferWay, TransferError> {
        let client = self.client.java().ok_or(TransferError::Failed)?;
        let leaving = Leaving(client);
        let sent = seamless_transfer::send(server, self, client, host, port, data).await;
        drop(leaving);
        let name = &self.gameprofile.name;
        match sent {
            Ok(way) => Ok(way),
            Err(NotSent::Impossible(reason)) => {
                debug!("{name} needs a new connection to {host}:{port}: {reason}");
                self.connect_to(host, port).await
            }
            Err(NotSent::Stays(error)) => {
                if let TransferError::Refused(reason) = &error {
                    let reason = reason.clone().get_text();
                    info!("{name} stays, {host}:{port} did not let them in: {reason}");
                }
                Err(error)
            }
        }
    }

    async fn connect_to(&self, host: &str, port: u16) -> Result<TransferWay, TransferError> {
        if self.client.try_enqueue_transfer(host, port).finish().await {
            Ok(TransferWay::NewConnection)
        } else {
            Err(TransferError::Failed)
        }
    }

    /// How the player came from another server. `None` for those who connected here themselves.
    ///
    /// Known from the first event of the player on.
    pub fn transfer_arrival(&self) -> Option<TransferArrival> {
        self.client.java()?.transfer_arrival()
    }

    /// Whether the client shows the world and has the chunks around the player.
    pub(crate) fn sees_surroundings(&self) -> bool {
        if !self.has_client_loaded() || self.is_changing_dimension.load(Ordering::Relaxed) {
            return false;
        }
        let view = self.watched_section.load();
        let radius = (NonZeroI32::from(view.view_distance).get()).min(ARRIVAL_CHUNK_RADIUS);
        let sender = self
            .chunk_sender
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        (-radius..=radius)
            .all(|x| (-radius..=radius).all(|z| sender.is_chunk_ready(&view.center.add_raw(x, z))))
    }
}
