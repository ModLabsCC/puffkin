use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use rustc_hash::FxHashMap;
use tokio::{sync::oneshot, time::timeout};

use super::PreparedChunks;
use crate::net::{
    GameProfile, PlayerConfig,
    java::hand_over::{HandedConnection, PlaySession},
};
use crate::server::{ReservedSession, Server};

/// How long the connection of a player and what belongs to it wait for each other.
pub(super) const ARRIVAL_LIMIT: Duration = Duration::from_secs(10);

/// Names a player on the way. Whoever has it can continue the connection, so it is only good once.
pub(super) type Token = [u8; 32];

/// A player whose connection is about to continue on this server.
pub(super) struct Arrival {
    pub profile: GameProfile,
    pub config: PlayerConfig,
    pub connection: HandedConnection,
    /// `None` if the client has to go to the configuration phase.
    pub play: Option<Box<PlaySession>>,
    /// For the plugins of this server.
    pub data: Vec<u8>,
    /// `None` for a player who comes back because they did not arrive.
    pub session: Option<ReservedSession>,
    pub chunks: Option<PreparedChunks>,
}

struct Waiting {
    arrival: oneshot::Receiver<Arrival>,
    /// Told once the connection is there.
    taken: oneshot::Sender<()>,
}

/// The players that this server waits for.
#[derive(Default)]
pub struct Arrivals(Mutex<FxHashMap<Token, Waiting>>);

impl Arrivals {
    fn lock(&self) -> MutexGuard<'_, FxHashMap<Token, Waiting>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits for a connection with this token until the result is dropped.
    pub(super) fn expect(&self, token: Token) -> ExpectedArrival<'_> {
        let (sender, arrival) = oneshot::channel();
        let (taken, was_taken) = oneshot::channel();
        self.lock().insert(token, Waiting { arrival, taken });
        ExpectedArrival {
            arrivals: self,
            token,
            sender: Some(sender),
            was_taken,
        }
    }

    /// The player of a connection with this token. `None` if nobody expects it.
    pub(super) async fn take(&self, token: &Token) -> Option<Arrival> {
        let Waiting { arrival, taken } = self.lock().remove(token)?;
        let _ = taken.send(());
        timeout(ARRIVAL_LIMIT, arrival).await.ok()?.ok()
    }
}

pub(super) struct ExpectedArrival<'a> {
    arrivals: &'a Arrivals,
    token: Token,
    sender: Option<oneshot::Sender<Arrival>>,
    was_taken: oneshot::Receiver<()>,
}

impl ExpectedArrival<'_> {
    /// Lets the connection continue, and waits a moment for it if it is not there yet. Whether it
    /// came.
    pub async fn complete(mut self, server: &Server, arrival: Arrival) -> bool {
        let Some(sender) = self.sender.take() else {
            return false;
        };
        if sender.send(arrival).is_err() {
            return false;
        }
        tokio::select! {
            taken = timeout(ARRIVAL_LIMIT, &mut self.was_taken) => matches!(taken, Ok(Ok(()))),
            () = server.stop_token.cancelled() => false,
        }
    }
}

impl Drop for ExpectedArrival<'_> {
    fn drop(&mut self) {
        self.arrivals.lock().remove(&self.token);
    }
}
