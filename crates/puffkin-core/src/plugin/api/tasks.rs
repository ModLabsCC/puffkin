//! Waiting in a native plugin.
//!
//! The server waits for every handler of an event, without a limit. For most events a server
//! thread stands still meanwhile, often the one that ticks. A handler that waits there for a
//! website, a database or a large file holds up the server for all players, so it must not. The
//! server cannot see that a native plugin only waits, so nothing stops such a handler.
//!
//! | The plugin | Use |
//! | :-- | :-- |
//! | only wants to know about an event | [`Context::register_event_background`] |
//! | starts long work in a handler, command or `on_load` | [`Context::spawn_task`] |
//! | needs an answer to change an event that only one player waits for, such as login or chat | [`with_plugin_runtime`] in a blocking handler |
//! | needs an answer to change any other event | see below |
//!
//! No handler can wait for an answer that changes any other event. Ask for it earlier, such as
//! when the player joins, and keep it. Or cancel the event, ask in a task and do what the event
//! was about once the answer is there. The event is over by then, so a task changes the player or
//! the world itself.
//!
//! A native plugin has its own copy of Tokio, and that copy does not know the server's runtime.
//! Timers, sockets and `tokio::spawn` panic in a handler, unless they run in one of the ways
//! above. `block_on`, and `#[with_runtime]` which uses it, work too, but the thread stands still
//! until they are done, even in an event that only one player waits for.
//!
//! ```ignore
//! impl EventRwHandler<PlayerLoginEvent> for BanCheck {
//!     fn handle<'a>(
//!         &'a self,
//!         _server: &'a Arc<Server>,
//!         event: &'a mut PlayerLoginEvent,
//!     ) -> BoxFuture<'a, ()> {
//!         Box::pin(with_plugin_runtime(async move {
//!             if self.is_banned(&event.player).await {
//!                 event.set_cancelled(true);
//!             }
//!         }))
//!     }
//! }
//! ```

use std::sync::{Arc, LazyLock};

use tokio::{runtime::Runtime, task::JoinHandle};
use tokio_util::{
    context::{RuntimeExt, TokioContext},
    sync::CancellationToken,
    task::TaskTracker,
};

#[cfg(doc)]
use super::Context;

/// The runtime of this copy of Tokio: every native plugin has its own.
#[expect(clippy::expect_used, reason = "nothing can wait without a runtime")]
pub static PLUGIN_RUNTIME: LazyLock<Arc<Runtime>> =
    LazyLock::new(|| Arc::new(Runtime::new().expect("failed to start the plugin's runtime")));

/// Lets `future` use Tokio's timers and sockets, whichever thread polls it.
///
/// No thread stands still while it waits, but whoever awaits the future still does. See the
/// [module](self) for the events that may wait.
pub fn with_plugin_runtime<F: Future>(future: F) -> TokioContext<F> {
    PLUGIN_RUNTIME.wrap(future)
}

/// The background tasks of one plugin.
#[derive(Clone, Default)]
pub(crate) struct PluginTasks {
    running: TaskTracker,
    stopped: CancellationToken,
}

impl PluginTasks {
    pub(crate) fn spawn<F>(&self, task: F) -> JoinHandle<Option<F::Output>>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        let stopped = self.stopped.clone();
        let task = async move {
            // `run_until_cancelled` polls the task once even then
            if stopped.is_cancelled() {
                return None;
            }
            stopped.run_until_cancelled(task).await
        };
        self.running.spawn_on(task, PLUGIN_RUNTIME.handle())
    }

    /// Ends every task the next time it waits, and refuses further ones.
    pub(crate) fn stop(&self) {
        self.stopped.cancel();
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.running.is_empty()
    }
}
