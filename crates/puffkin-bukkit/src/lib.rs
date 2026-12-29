//! Runs Bukkit, Spigot and Paper plugins on the Open Bukkit Layer.
//!
//! The layer is one native plugin that starts a Java runtime and implements the Bukkit API on the
//! server functions this crate provides. Nothing is started without a `.jar` plugin, or when all of
//! them can be converted to Wasm.

use std::{
    any::Any,
    path::{Path, PathBuf},
    sync::{
        Arc, Weak,
        atomic::{AtomicBool, Ordering},
    },
};

use puffkin_config::plugins::BukkitConfig;
use puffkin_core::build_info::version;
use puffkin_core::plugin::{
    Context, Plugin, PluginFuture, PluginMetadata,
    loader::{LoaderError, PluginLoadFuture, PluginLoader, PluginUnloadFuture},
};
use puffkin_wasm_host::WasmPluginLoader;
use tokio::sync::Mutex;

use crate::{bridge::Bridge, converted::Converted, manifest::Manifest};

mod access;
mod advancements;
mod blocks;
mod bossbars;
mod bridge;
mod chunks;
mod client;
mod commands;
mod convert;
mod converted;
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

/// Loads `.jar` plugins. They share one Java runtime, which their first `on_load` starts, unless
/// all of them run converted.
pub struct BukkitPluginLoader {
    layer: Arc<Layer>,
    wasm: Arc<WasmPluginLoader>,
    /// Set by the first jar, for all of them.
    converted: Mutex<Option<Converted>>,
    /// Whether a jar was loaded for Java.
    needs_java: AtomicBool,
}

impl BukkitPluginLoader {
    #[must_use]
    pub fn new(config: BukkitConfig, wasm: Arc<WasmPluginLoader>) -> Self {
        Self {
            wasm,
            converted: Mutex::new(None),
            needs_java: AtomicBool::new(false),
            layer: Arc::new(Layer {
                config,
                state: Mutex::new(State::Idle),
            }),
        }
    }
}

impl BukkitPluginLoader {
    /// The jar as a Wasm plugin, or nothing when the jars run on Java.
    async fn convert(&self, jar: &Path) -> Result<Option<Vec<u8>>, LoaderError> {
        let mut converted = self.converted.lock().await;
        let old = converted.take();
        let jar = jar.to_owned();
        let work = move || {
            let jar = match converted::full_path(&jar) {
                Ok(jar) => jar,
                Err(e) => return (old, Err(e.to_string())),
            };
            let mut converted = old.unwrap_or_else(|| Converted::folder_of(&jar));
            let wasm = converted.take(&jar);
            (Some(converted), wasm)
        };
        let (new, wasm) = tokio::task::spawn_blocking(work)
            .await
            .map_err(|e| LoaderError::RuntimeError(e.to_string()))?;
        *converted = new;
        drop(converted);
        wasm.map_err(LoaderError::RuntimeError)
    }
}

fn is_jar(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("jar"))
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
        version: version().into(),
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
            if self.layer.config.convert
                && let Some(wasm) = self.convert(path).await?
            {
                return self.wasm.load_made(path, &wasm).await;
            }
            self.needs_java.store(true, Ordering::Relaxed);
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
        is_jar(path)
    }

    fn unload(&self, _data: Box<dyn Any + Send + Sync>) -> PluginUnloadFuture<'_> {
        Box::pin(async { Ok(()) })
    }

    /// A process can start Java only once.
    fn can_unload(&self) -> bool {
        !self.needs_java.load(Ordering::Relaxed)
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
