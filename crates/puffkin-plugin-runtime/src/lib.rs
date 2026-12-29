mod activity;
mod chain;
mod compute_limit;
mod executor;
mod lifecycle;
mod policy;
mod spawn;

pub use chain::current_packet_writer;
pub use compute_limit::{ComputeLimit, count_epochs};
pub use executor::{
    CallProgress, LegacyGuestScope, LegacyStore, PendingCall, StoreDataMut, StoreExecutor,
    StoreFuture, StoreHandle,
};
pub use lifecycle::{DriverError, DriverJoin, DriverState, failure_message, failure_reason};
pub use policy::{LegacySyncReentry, StorePolicy};
pub use spawn::{RuntimeSpawner, SpawnError, SpawnFuture};

#[cfg(test)]
pub(crate) use chain::MAX_SYNC_REENTRY_DEPTH;

#[cfg(test)]
#[expect(
    clippy::expect_used,
    reason = "tests fail on a broken setup instead of handling it"
)]
mod tests;
