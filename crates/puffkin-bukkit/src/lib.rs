//! Runs Bukkit, Spigot and Paper plugins on the Open Bukkit Layer.
//!
//! The layer is one native plugin that starts a Java runtime and implements the Bukkit API on the
//! server functions this crate provides. Nothing is started without a `.jar` plugin.

use std::{
    any::Any,
    path::{Path, PathBuf},
    sync::{
        Arc, Weak,
        atomic::{AtomicBool, Ordering},
    },
};

use pumpkin_config::plugins::BukkitConfig;
use pumpkin_core::plugin::{
    Context, Plugin, PluginFuture, PluginMetadata,
    loader::{LoaderError, PluginLoadFuture, PluginLoader, PluginUnloadFuture},
};
use tokio::sync::Mutex;

use crate::{bridge::Bridge, manifest::Manifest};

mod access;
mod advancements;
mod blocks;
mod bossbars;
mod bridge;
mod chunks;
mod client;
mod commands;
mod convert;
mod data_values;
mod dispatch;
mod drafts;
mod effects;
mod entities;
mod events;
mod game_events;
mod install;
mod inventories;
mod items;
mod log;
mod main_thread;
mod manifest;
mod menu_events;
mod minecraft;
mod network;
mod packets;
mod players;
mod recipes;
mod registry;
mod scoreboard;
mod server;
mod server_properties;
mod values;
mod world;
mod world_events;
mod worlds;

/// Loads `.jar` plugins. They share one Java runtime, which their first `on_load` starts.
pub struct BukkitPluginLoader {
    layer: Arc<Layer>,
}

impl BukkitPluginLoader {
    #[must_use]
    pub fn new(config: BukkitConfig) -> Self {
        Self {
            layer: Arc::new(Layer {
                config,
                state: Mutex::new(State::Idle),
            }),
        }
    }
}

struct Layer {
    config: BukkitConfig,
    state: Mutex<State>,
}

enum State {
    Idle,
    Running(Arc<Bridge>),
    Failed(String),
    Stopped,
}

impl Layer {
    /// Starts the layer with every jar in the folder, for the first of them.
    async fn start(&self, context: &Arc<Context>, plugins: &Path) -> Result<Arc<Bridge>, String> {
        let mut state = self.state.lock().await;
        match &*state {
            State::Running(bridge) => return Ok(bridge.clone()),
            State::Failed(reason) => return Err(reason.clone()),
            State::Stopped => return Err("the server is stopping".into()),
            State::Idle => {}
        }
        let started = match install::ensure(plugins, self.config.download_layer).await {
            Ok(()) => Bridge::start(own_context(context), plugins, &self.config).await,
            Err(reason) => Err(reason),
        };
        *state = match &started {
            Ok(bridge) => State::Running(bridge.clone()),
            Err(reason) => State::Failed(reason.clone()),
        };
        started
    }

    /// Stops all of them with the first that unloads: a loader that can't unload is only asked
    /// to when the server stops.
    async fn stop(&self) {
        let state = std::mem::replace(&mut *self.state.lock().await, State::Stopped);
        if let State::Running(bridge) = state {
            bridge.stop().await;
        }
    }
}

/// The layer's own registrations. Under a jar's name they would go away when that jar fails.
fn own_context(jar: &Context) -> Arc<Context> {
    let metadata = PluginMetadata {
        name: "openbukkit".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        authors: Vec::new(),
        description: env!("CARGO_PKG_DESCRIPTION").into(),
        dependencies: Vec::new(),
        permissions: Vec::new(),
    };
    Arc::new(Context::new(
        metadata,
        jar.server.clone(),
        jar.plugin_manager.clone(),
        jar.logger.clone(),
    ))
}

impl PluginLoader for BukkitPluginLoader {
    fn load<'a>(&'a self, path: &'a Path) -> PluginLoadFuture<'a> {
        Box::pin(async move {
            if !self.layer.config.enabled {
                return Err(LoaderError::RuntimeError(
                    "Bukkit plugins are off (plugins.bukkit.enabled)".into(),
                ));
            }
            let jar = path.to_owned();
            let manifest = tokio::task::spawn_blocking(move || Manifest::read(&jar))
                .await
                .map_err(|e| LoaderError::RuntimeError(e.to_string()))?
                .map_err(LoaderError::RuntimeError)?;
            let plugin = BukkitPlugin {
                name: manifest.name.clone(),
                folder: path.parent().map(Path::to_owned).unwrap_or_default(),
                layer: Arc::downgrade(&self.layer),
                loaded: AtomicBool::new(false),
            };
            let metadata = PluginMetadata {
                name: manifest.name,
                version: manifest.version,
                authors: manifest.authors,
                description: manifest.description,
                // The layer orders its plugins itself
                dependencies: Vec::new(),
                permissions: Vec::new(),
            };
            let data: Box<dyn Any + Send + Sync> = Box::new(());
            Ok((Arc::new(plugin) as Arc<dyn Plugin>, metadata, data))
        })
    }

    fn can_load(&self, path: &Path) -> bool {
        path.extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("jar"))
    }

    fn unload(&self, _data: Box<dyn Any + Send + Sync>) -> PluginUnloadFuture<'_> {
        Box::pin(async { Ok(()) })
    }

    /// A process can start Java only once.
    fn can_unload(&self) -> bool {
        false
    }
}

/// Stands for one jar in the server's plugin list.
struct BukkitPlugin {
    name: String,
    folder: PathBuf,
    layer: Weak<Layer>,
    loaded: AtomicBool,
}

impl Plugin for BukkitPlugin {
    fn on_load(&self, context: Arc<Context>) -> PluginFuture<'_, Result<(), String>> {
        Box::pin(async move {
            let layer = self.layer.upgrade().ok_or("the plugin loader is gone")?;
            let bridge = layer.start(&context, &self.folder).await?;
            bridge.check(&self.name)?;
            self.loaded.store(true, Ordering::Relaxed);
            Ok(())
        })
    }

    fn on_unload(&self, _context: Arc<Context>) -> PluginFuture<'_, Result<(), String>> {
        Box::pin(async move {
            // Also called for a jar that failed, which must not stop the others
            if self.loaded.load(Ordering::Relaxed)
                && let Some(layer) = self.layer.upgrade()
            {
                layer.stop().await;
            }
            Ok(())
        })
    }
}
