use std::{
    sync::{Arc, PoisonError},
    time::{Duration, Instant},
};

use puffkin_config::AfterCrash;
use puffkin_util::text::{TextComponent, color::NamedColor};
use tracing::{error, warn};

use super::{Context, PluginManager};
use crate::{SERVER_EXIT_CODE, server::Server};

/// A plugin that crashes again within this time stays off.
const RESTART_INTERVAL: Duration = Duration::from_mins(5);

impl PluginManager {
    /// Unloads the plugin that `context` was made for, because nothing of it can run any more, and
    /// does what the settings say about that.
    pub async fn handle_crash(self: &Arc<Self>, context: &Arc<Context>, reason: &str) {
        let path = self
            .plugins
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .find(|plugin| Arc::ptr_eq(&plugin.context, context))
            .map(|plugin| plugin.path.clone());
        let Some(path) = path else {
            return;
        };
        // Fails if the plugin is being unloaded already, which then reports the error.
        if self.unload_context(context).await.is_err() {
            return;
        }
        let name = &context.get_metadata().name;
        error!("Unloaded plugin {name}, because it crashed: {reason}");

        let server = &context.server;
        if server.stop_token.is_cancelled() {
            return;
        }
        let outcome = match server.advanced_config.plugins.after_crash_of(name) {
            AfterCrash::Stop => {
                error!("Stopping the server, because plugin {name} crashed");
                SERVER_EXIT_CODE.store(1, std::sync::atomic::Ordering::Release);
                server.stop();
                return;
            }
            AfterCrash::Unload => "is off now",
            AfterCrash::Restart if !self.may_restart(name) => {
                warn!("Plugin {name} stays off, because it crashed twice within five minutes");
                "stays off, because it crashed twice within five minutes"
            }
            AfterCrash::Restart => match self.try_load_plugin(server, &path).await {
                Ok(_) => "was started again",
                Err(error) => {
                    error!("Failed to start plugin {name} again: {error}");
                    "could not be started again"
                }
            },
        };
        tell_operators(server, &format!("Plugin {name} crashed and {outcome}"));
    }

    /// Whether the last restart of this plugin is long enough ago. Counts as one if so.
    fn may_restart(&self, name: &str) -> bool {
        let now = Instant::now();
        let mut restarts = self
            .crash_restarts
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if restarts
            .get(name)
            .is_some_and(|last| now.duration_since(*last) < RESTART_INTERVAL)
        {
            return false;
        }
        restarts.insert(name.to_owned(), now);
        true
    }
}

fn tell_operators(server: &Server, message: &str) {
    let message = TextComponent::text(message.to_owned()).color_named(NamedColor::Red);
    for player in server.get_all_players() {
        if player.permission_lvl.load() >= server.basic_config.op_permission_level {
            player.send_system_message(&message);
        }
    }
}
