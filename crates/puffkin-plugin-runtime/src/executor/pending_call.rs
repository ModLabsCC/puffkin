use std::{future::pending, time::Duration};

use tokio::{
    sync::{oneshot, watch},
    time::{Instant, timeout},
};

use super::StoreHandle;
use crate::{activity::Waiting, chain::WriterCallback, policy::StorePolicy};

/// A guest call its Store accepted. The call runs to its end even if this is dropped.
pub struct PendingCall<T, P, R> {
    pub(super) handle: StoreHandle<T, P>,
    pub(super) receiver: oneshot::Receiver<wasmtime::Result<R>>,
    pub(super) progress: CallProgress,
    /// The writer waits only as long as this call is awaited, not as long as its guest tasks.
    pub(super) writer_callback: Option<WriterCallback>,
}

/// Tells whether a guest call is still going on, without keeping it or its result.
#[derive(Clone)]
pub struct CallProgress(pub(super) watch::Receiver<Waiting>);

impl CallProgress {
    #[must_use]
    pub fn has_ended(&self) -> bool {
        self.0.has_changed().is_err()
    }

    /// Returns once the call has only waited for something outside the server for `limit`
    /// altogether. A call that waits for another guest call gets twice as long, so that whoever
    /// awaits that one can go on without it first.
    async fn has_waited(mut self, limit: Duration) {
        let mut waited = Duration::ZERO;
        loop {
            let limit = match self.reaches(|waiting| waiting != Waiting::No).await {
                Waiting::OtherGuest => limit * 2,
                _ => limit,
            };
            let since = Instant::now();
            let resumes = self.reaches(|waiting| waiting == Waiting::No);
            if timeout(limit.saturating_sub(waited), resumes)
                .await
                .is_err()
            {
                return;
            }
            waited += since.elapsed();
        }
    }

    /// Never returns once the call has ended, as its result is about to arrive.
    async fn reaches(&mut self, wanted: impl Fn(Waiting) -> bool) -> Waiting {
        let reached = self.0.wait_for(|waiting| wanted(*waiting)).await;
        let Some(waiting) = reached.map(|waiting| *waiting).ok() else {
            pending().await
        };
        waiting
    }
}

impl<T, P, R> PendingCall<T, P, R>
where
    T: Send + 'static,
    P: StorePolicy,
{
    #[must_use]
    pub fn progress(&self) -> CallProgress {
        self.progress.clone()
    }

    /// Waits for the result, however long that takes.
    ///
    /// # Errors
    ///
    /// Returns an error if the guest call or the Store driver failed
    pub async fn result(mut self) -> wasmtime::Result<R> {
        self.receive().await
    }

    /// Waits for the result, but returns the call once it has only waited for something outside
    /// the server for `limit`. Time in which the guest or the server works does not count.
    ///
    /// # Errors
    ///
    /// Returns the call if it still waits
    pub async fn result_within(mut self, limit: Duration) -> Result<wasmtime::Result<R>, Self> {
        let waited = self.progress().has_waited(limit);
        tokio::select! {
            biased;
            result = self.receive() => return Ok(result),
            () = waited => {}
        }
        drop(self.writer_callback.take());
        Err(self)
    }

    async fn receive(&mut self) -> wasmtime::Result<R> {
        self.handle
            .receive_result(
                &mut self.receiver,
                "Wasm plugin guest call did not complete",
            )
            .await
    }
}
