//! Players who go to another server of the network, and those who come from one
//!
//! [`Player::transfer_with`] sends a player. If the servers have
//! [seamless transfers](https://github.com/ModLabsCC/puffkin/blob/main/docs/seamless-transfer.md), the
//! player keeps their connection and mostly sees no screen of the game. A plugin on both servers can
//! cover the moment in between:
//!
//! ```rust,ignore
//! // The other server is ready. The player leaves once this is over
//! transfer::on_departure(async |departure| {
//!     fade_to_black(&departure.player);
//!     scheduler::wait(Duration::from_millis(500)).await;
//! });
//!
//! // The player is there, and so are the chunks around them
//! transfer::on_arrival(async |player, _arrival| fade_back(&player));
//! ```
//!
//! # What goes along
//!
//! A little data, such as where the player should appear. It comes from [`Transfer::data`] or
//! [`Departure::set_data`]. On the other server, [`Player::get_arrival`] has it from the first event of
//! the player on, for example when a handler of
//! [`PlayerSpawnLocationEvent`](crate::events::PlayerSpawnLocationEvent) decides where they appear
//!
//! Only servers that know the secret of the network can send it, so the player can't change it
//!
//! Cookies also go along with a new connection: `store_cookie` and `get_cookie` of
//! [`JavaPlayer`](crate::JavaPlayer). Players can change those

use crate::{
    Player,
    events::{self, EventAccessError},
    host::{event::Event, transfer as host},
};
pub use host::{Arrival, TransferError, TransferWay};

/// Where to send a player and how, for [`Player::transfer_with`]
#[derive(Clone, Debug)]
pub struct Transfer {
    host: String,
    port: u16,
    data: Vec<u8>,
    new_connection: bool,
}

impl Transfer {
    pub fn new(host: impl Into<String>, port: u16) -> Self {
        Self {
            host: host.into(),
            port,
            data: Vec::new(),
            new_connection: false,
        }
    }

    /// Gives the player something for the plugins of the other server, up to 64 KiB
    ///
    /// It gets lost if the player has to connect again or a proxy like Velocity switches the server
    #[must_use]
    pub fn data(mut self, data: impl Into<Vec<u8>>) -> Self {
        self.data = data.into();
        self
    }

    /// Lets the player connect again, even if they could keep their connection
    #[must_use]
    pub const fn by_new_connection(mut self) -> Self {
        self.new_connection = true;
        self
    }
}

impl Player {
    /// Sends the player to another server, and waits until they leave or it is clear that they stay
    ///
    /// Do not wait for it where the server stands still for the handler, such as in an event of a
    /// block. [`scheduler::spawn`](crate::scheduler::spawn) helps there
    ///
    /// # Errors
    ///
    /// Says why the player is still here. They are not told, unlike with
    /// [`transfer`](Self::transfer)
    pub async fn transfer_with(&self, transfer: Transfer) -> Result<TransferWay, TransferError> {
        let request = host::TransferRequest {
            host: transfer.host,
            port: transfer.port,
            data: transfer.data,
            new_connection: transfer.new_connection,
        };
        host::send(self, request).await
    }

    /// How the player came from another server. [`None`] for those who connected here themselves
    #[must_use]
    pub fn get_arrival(&self) -> Option<Arrival> {
        host::get_arrival(self)
    }
}

/// Another server is ready for a player, see [`on_departure`]
pub struct Departure<'a> {
    pub player: Player,
    pub host: String,
    pub port: u16,
    /// What the other server expects. It can still become a more noticeable one, for example if the
    /// player dies meanwhile
    pub way: TransferWay,
    /// What the player has for the plugins of the other server
    pub data: Vec<u8>,
    event: &'a Event,
}

impl Departure<'_> {
    /// Replaces what the player has for the plugins of the other server, up to 64 KiB
    ///
    /// # Errors
    ///
    /// Returns [`EventAccessError`] if the handler took too long
    pub fn set_data(&self, data: &[u8]) -> Result<(), EventAccessError> {
        (self.event.set_departure_data(data)).map_err(|()| EventAccessError)
    }

    /// Lets the player stay on this server
    ///
    /// # Errors
    ///
    /// Returns [`EventAccessError`] if the handler took too long
    pub fn cancel(&self) -> Result<(), EventAccessError> {
        (self.event.cancel_departure()).map_err(|()| EventAccessError)
    }
}

/// Runs the handler once another server is ready for a player who keeps their connection
///
/// They leave when it is over, and play on until then. After 10 seconds, they stay instead. It does not
/// run for players who connect again:
/// [`PlayerTransferEvent`](crate::events::PlayerTransferEvent) comes before every transfer
///
/// [`unregister_event_handler`](crate::events::unregister_event_handler) takes the returned id
pub fn on_departure(handler: impl AsyncFn(Departure<'_>) + Send + Sync + 'static) -> u32 {
    let id = events::register_raw(async move |event| {
        if let Ok(departure) = event.departure() {
            let departure = Departure {
                player: departure.player,
                host: departure.host,
                port: departure.port,
                way: departure.way,
                data: departure.data,
                event,
            };
            handler(departure).await;
        }
    });
    host::register_departure_handler(id);
    id
}

/// Runs the handler once a player from another server sees the world and the chunks around them, at the
/// latest after 10 seconds
///
/// It also runs for a player who left this server and could not get to the other one. Then `came_back`
/// is set
///
/// [`unregister_event_handler`](crate::events::unregister_event_handler) takes the returned id
pub fn on_arrival(handler: impl AsyncFn(Player, Arrival) + Send + Sync + 'static) -> u32 {
    let id = events::register_raw(async move |event| {
        if let Ok(arrived) = event.arrived_player() {
            handler(arrived.player, arrived.arrival).await;
        }
    });
    host::register_arrival_handler(id);
    id
}
