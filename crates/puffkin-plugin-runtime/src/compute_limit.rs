//! Stops guests that compute without end. The server stands still for most of their calls, and a
//! stop waits for them.

use std::{
    io,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    thread,
    time::Duration,
};

use thiserror::Error;
use wasmtime::{Engine, Store, UpdateDeadline};

/// How often a guest that runs is interrupted to look at it.
const EPOCH: Duration = Duration::from_millis(100);

/// How many epochs a guest can compute without a pause: ten seconds. A call has them for itself.
pub const EPOCH_LIMIT: u32 = 100;

#[derive(Debug, Error)]
#[error(
    "the plugin computed for {} seconds without a pause",
    (EPOCH * EPOCH_LIMIT).as_secs()
)]
pub struct ComputedTooLong;

/// Counts the epochs of `engine` until it is dropped. Its guests need that to be interrupted.
///
/// This has a thread of its own, because guests can keep all those of the async runtime busy.
///
/// # Errors
///
/// Returns an error if the thread cannot start
pub fn count_epochs(engine: &Engine) -> io::Result<()> {
    let engine = engine.weak();
    let count = move || {
        loop {
            thread::sleep(EPOCH);
            let Some(engine) = engine.upgrade() else {
                return;
            };
            engine.increment_epoch();
        }
    };
    thread::Builder::new()
        .name("plugin epochs".into())
        .spawn(count)
        .map(drop)
}

/// The time the guests of one Store computed since they last paused.
#[derive(Default)]
pub struct ComputeLimit {
    epochs: Arc<AtomicU32>,
}

impl ComputeLimit {
    /// Interrupts the guests of `store` in every epoch, and ends them with [`ComputedTooLong`]
    /// once they reach the limit. In between, other tasks of the async runtime get their turn.
    pub fn apply<T>(&self, store: &mut Store<T>) {
        let epochs = Arc::clone(&self.epochs);
        store.set_epoch_deadline(1);
        store.epoch_deadline_callback(move |_| {
            if epochs.fetch_add(1, Ordering::Relaxed) >= EPOCH_LIMIT {
                return Err(ComputedTooLong.into());
            }
            Ok(UpdateDeadline::Yield(1))
        });
    }

    /// Gives the guests the whole time again, because they paused or another call starts.
    pub fn restart(&self) {
        self.epochs.store(0, Ordering::Relaxed);
    }
}
