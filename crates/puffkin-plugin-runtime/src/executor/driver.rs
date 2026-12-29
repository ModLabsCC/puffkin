use std::{
    future::poll_fn,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use futures::{StreamExt, stream::FuturesUnordered};
use tokio::{
    sync::{mpsc, oneshot},
    time::{sleep, timeout},
};
use wasmtime::{Store, component::Accessor};

use super::jobs::{AccessorJob, GuestStoreJob, StoreJob};
use crate::{
    chain::ReentryState,
    lifecycle::{DriverError, DriverState, Lifecycle, failure_message},
};

pub(super) enum StoreMessage<T> {
    Call(Box<dyn StoreJob<T>>),
    GuestCall(Box<dyn GuestStoreJob<T>>),
    Shutdown(Box<dyn StoreJob<T>>),
}

pub(super) enum ControlMessage {
    Dropped,
    Discarded,
}

fn control_result(message: Option<&ControlMessage>) -> wasmtime::Result<()> {
    match message {
        Some(ControlMessage::Dropped) => Err(wasmtime::Error::msg(
            "Wasm plugin store lifecycle control was dropped before shutdown",
        )),
        Some(ControlMessage::Discarded) => Ok(()),
        None => Err(wasmtime::Error::msg(
            "Wasm plugin store submission channel closed before shutdown",
        )),
    }
}

/// How long a stopping Store waits for its calls in progress, and then for the tasks its guest
/// left running.
const DRAIN_LIMIT: Duration = Duration::from_secs(5);

/// How long the guest can wait for something outside the server while it unloads.
const UNLOAD_LIMIT: Duration = Duration::from_secs(10);

/// Returns once `limit` is over, unless a call still keeps the server busy.
async fn only_waiting(reentry: &ReentryState, limit: Duration) {
    loop {
        sleep(limit).await;
        if !reentry.has_busy_call() {
            return;
        }
    }
}

/// Lets the calls in progress finish. The server saves its worlds after this, so those that only
/// wait for something outside it are dropped after a while.
// TODO: one `spawn_accessor_job` helper for the four identical accessor job spawns here and
// in `run_shutdown_with_accessor` and `run_concurrent_driver`.
async fn drain_active_calls_with_accessor<T: Send + 'static>(
    accessor: &Accessor<T>,
    active_calls: &mut FuturesUnordered<wasmtime::component::JoinHandle>,
    accessor_receiver: &mut mpsc::UnboundedReceiver<Box<dyn AccessorJob<T>>>,
    reentry: &ReentryState,
) -> wasmtime::Result<()> {
    let limit = only_waiting(reentry, DRAIN_LIMIT);
    tokio::pin!(limit);
    while !active_calls.is_empty() {
        tokio::select! {
            biased;
            Some(()) = active_calls.next() => {}
            Some(accessor_job) = accessor_receiver.recv() => {
                active_calls.push(
                    accessor.spawn(async move |accessor| accessor_job.run(accessor).await)?,
                );
            }
            () = &mut limit => {
                tracing::warn!("A Wasm plugin still waits for something outside the server while it is unloaded, dropping its calls");
                for call in active_calls.iter() {
                    call.abort();
                }
                active_calls.clear();
            }
        }
    }
    Ok(())
}

/// Lets the guest's background tasks finish. The server saves its worlds after this, so a task
/// that never ends is dropped with the Store.
async fn drain_background_tasks<T: Send + 'static>(accessor: &Accessor<T>) {
    let drained = poll_fn(|cx| accessor.poll_no_interesting_tasks(cx));
    if timeout(DRAIN_LIMIT, drained).await.is_err() {
        tracing::warn!("A Wasm plugin left tasks running after it was unloaded, dropping them");
    }
}

async fn run_shutdown_with_accessor<T: Send + 'static>(
    accessor: &Accessor<T>,
    active_calls: &mut FuturesUnordered<wasmtime::component::JoinHandle>,
    accessor_receiver: &mut mpsc::UnboundedReceiver<Box<dyn AccessorJob<T>>>,
    reentry: &ReentryState,
    job: Box<dyn StoreJob<T>>,
) -> wasmtime::Result<()> {
    let shutdown_fut = job.run_concurrent(accessor);
    let limit = only_waiting(reentry, UNLOAD_LIMIT);
    tokio::pin!(shutdown_fut, limit);
    let result = loop {
        tokio::select! {
            res = &mut shutdown_fut => break res,
            // The caller learns from the dropped job that the guest did not unload.
            () = &mut limit => return Ok(()),
            Some(()) = active_calls.next(), if !active_calls.is_empty() => {}
            Some(accessor_job) = accessor_receiver.recv() => {
                active_calls.push(
                    accessor.spawn(async move |accessor| accessor_job.run(accessor).await)?,
                );
            }
        }
    };
    drain_active_calls_with_accessor(accessor, active_calls, accessor_receiver, reentry).await?;
    result
}

// TODO: the `StoreMessage` match exists twice (accepting and draining); move it into one helper
// and drop the `too_many_lines` allow.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub(super) async fn run_concurrent_driver<T>(
    mut store: Store<T>,
    mut receiver: mpsc::Receiver<StoreMessage<T>>,
    mut accessor_receiver: mpsc::UnboundedReceiver<Box<dyn AccessorJob<T>>>,
    mut control: mpsc::UnboundedReceiver<ControlMessage>,
    lifecycle: Arc<Lifecycle>,
    reentry: Arc<ReentryState>,
    ready: oneshot::Sender<()>,
    policy_name: &'static str,
) where
    T: Send + 'static,
{
    let loop_lifecycle = Arc::clone(&lifecycle);
    let result = store
        .run_concurrent(async move |accessor| -> wasmtime::Result<()> {
            loop_lifecycle.transition(DriverState::Accepting);
            let _ = ready.send(());
            let mut active_calls = FuturesUnordered::new();

            loop {
                let message = tokio::select! {
                    Some(()) = active_calls.next(), if !active_calls.is_empty() => {
                        continue;
                    }
                    Some(control_message) = control.recv() => {
                        loop_lifecycle.transition(DriverState::Draining);
                        receiver.close();
                        loop {
                            let message = tokio::select! {
                                Some(()) = active_calls.next(), if !active_calls.is_empty() => {
                                    continue;
                                }
                                Some(accessor_job) = accessor_receiver.recv() => {
                                    active_calls.push(
                                        accessor.spawn(async move |accessor| accessor_job.run(accessor).await)?,
                                    );
                                    continue;
                                }
                                message = receiver.recv() => message,
                            };
                            let Some(message) = message else {
                                break;
                            };
                            match message {
                                StoreMessage::Call(job) => {
                                    job.run_concurrent(accessor).await?;
                                }
                                StoreMessage::GuestCall(job) => {
                                    active_calls.push(accessor.spawn(async move |accessor| job.run_concurrent(accessor).await)?);
                                }
                                StoreMessage::Shutdown(job) => {
                                    drain_active_calls_with_accessor(accessor, &mut active_calls, &mut accessor_receiver, &reentry).await?;
                                    loop_lifecycle.transition(DriverState::Stopping);
                                    let result = run_shutdown_with_accessor(accessor, &mut active_calls, &mut accessor_receiver, &reentry, job).await;
                                    drain_background_tasks(accessor).await;
                                    return result;
                                }
                            }
                        }
                        drain_active_calls_with_accessor(accessor, &mut active_calls, &mut accessor_receiver, &reentry).await?;
                        loop_lifecycle.transition(DriverState::Stopping);
                        drain_background_tasks(accessor).await;
                        return control_result(Some(&control_message));
                    }
                    Some(accessor_job) = accessor_receiver.recv() => {
                        active_calls.push(
                            accessor.spawn(async move |accessor| accessor_job.run(accessor).await)?,
                        );
                        continue;
                    }
                    message = receiver.recv() => message,
                };
                let Some(message) = message else {
                    loop_lifecycle.transition(DriverState::Draining);
                    drain_active_calls_with_accessor(accessor, &mut active_calls, &mut accessor_receiver, &reentry).await?;
                    // The owner may have closed the submission channel while its control signal is still pending
                    let control_message = control.recv().await;
                    loop_lifecycle.transition(DriverState::Stopping);
                    drain_background_tasks(accessor).await;
                    return control_result(control_message.as_ref());
                };

                match message {
                    StoreMessage::Call(job) => {
                        job.run_concurrent(accessor).await?;
                    }
                    StoreMessage::GuestCall(job) => {
                        active_calls.push(accessor.spawn(async move |accessor| job.run_concurrent(accessor).await)?);
                    }
                    StoreMessage::Shutdown(job) => {
                        loop_lifecycle.transition(DriverState::Draining);
                        receiver.close();
                        drain_active_calls_with_accessor(accessor, &mut active_calls, &mut accessor_receiver, &reentry).await?;
                        loop_lifecycle.transition(DriverState::Stopping);
                        let result = run_shutdown_with_accessor(accessor, &mut active_calls, &mut accessor_receiver, &reentry, job).await;
                        drain_background_tasks(accessor).await;
                        return result;
                    }
                }
            }
        })
        .await;
    drop(store);

    match result {
        Ok(Ok(())) => lifecycle.transition(DriverState::Stopped),
        Ok(Err(error)) | Err(error) => {
            let error = Arc::new(DriverError::new(failure_message(&error)));
            tracing::error!(
                %error,
                wasm_plugin_policy = policy_name,
                "Wasm plugin store driver stopped"
            );
            lifecycle.transition(DriverState::Failed(error));
        }
    }
}

pub(super) struct DriverTaskGuard {
    pub(super) lifecycle: Arc<Lifecycle>,
    accepting: Arc<AtomicBool>,
    armed: bool,
}

impl DriverTaskGuard {
    pub(super) const fn new(lifecycle: Arc<Lifecycle>, accepting: Arc<AtomicBool>) -> Self {
        Self {
            lifecycle,
            accepting,
            armed: true,
        }
    }

    pub(super) fn disarm(&mut self) {
        self.accepting.store(false, Ordering::Release);
        self.armed = false;
    }
}

impl Drop for DriverTaskGuard {
    fn drop(&mut self) {
        if self.armed {
            self.accepting.store(false, Ordering::Release);
            self.lifecycle
                .transition(DriverState::Failed(Arc::new(DriverError::new(
                    "Wasm plugin store driver task ended without reporting a terminal state",
                ))));
        }
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use std::sync::Arc;

    use tokio::{
        sync::{mpsc, oneshot},
        time::{Duration, timeout},
    };
    use wasmtime::{Config, Engine, Store};

    use super::{ControlMessage, DriverState, Lifecycle, ReentryState, run_concurrent_driver};

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn submission_close_waits_for_owner_control() {
        submission_close_waits_for_owner_control_in().await;
    }

    async fn submission_close_waits_for_owner_control_in() {
        let mut config = Config::new();
        config.wasm_component_model(true);
        config.wasm_component_model_async(true);
        config.concurrency_support(true);
        let engine = Engine::new(&config).expect("test engine");
        let store = Store::new(&engine, ());
        let (sender, receiver) = mpsc::channel(1);
        let (_accessor_sender, accessor_receiver) = mpsc::unbounded_channel();
        let (control_sender, control_receiver) = mpsc::unbounded_channel();
        let lifecycle = Lifecycle::new();
        let (ready_sender, ready) = oneshot::channel();
        let driver = tokio::spawn(run_concurrent_driver(
            store,
            receiver,
            accessor_receiver,
            control_receiver,
            Arc::clone(&lifecycle),
            Arc::new(ReentryState::new()),
            ready_sender,
            "test",
        ));

        timeout(Duration::from_secs(10), async {
            ready.await.expect("driver should become ready");
            drop(sender);
            while lifecycle.state() != DriverState::Draining {
                tokio::task::yield_now().await;
            }
            assert!(control_sender.send(ControlMessage::Dropped).is_ok());
            driver.await.expect("driver task should finish");
        })
        .await
        .expect("owner control should stop the driver");

        let mut join = lifecycle.subscribe();
        let error = join
            .wait()
            .await
            .expect_err("owner drop should fail the driver");
        assert!(error.to_string().contains("control was dropped"));
    }
}
