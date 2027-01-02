#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![allow(clippy::significant_drop_in_scrutinee)]
// Not warn event sending macros
#![allow(unused_labels, deprecated)]

use std::{
    any::Any,
    path::{Path, PathBuf},
    sync::Arc,
};

use runtime::PluginRuntime;

use crate::{
    compiled::CompiledPlugins,
    concurrent_store::{LegacyGuestScope, LegacySyncReentry, TokioSpawner},
    plugin::{PluginInitError, WasmPlugin},
    scheduler::TaskScheduler,
    state::{FromResource, PluginHostState},
};
use puffkin_core::{
    plugin::{
        Context, Plugin as CorePlugin, PluginFuture, PluginMetadata,
        loader::{
            HashedPluginData, LoaderError, PluginLoadFuture, PluginLoader, PluginUnloadFuture,
        },
    },
    server::Server,
};

pub use compiled::compile_plugin;
use puffkin_plugin_bindings as bindings;
use puffkin_plugin_bindings::PluginPre;
pub use puffkin_plugin_bindings::puffkin;
use puffkin_plugin_runtime::{ComputeLimit, failure_reason};
use puffkin_util::published_mutex::{Publish, PublishedMutex, PublishingGuard};

use tokio::runtime::Handle;
use wasmtime::component::{Accessor, HasSelf, InstancePre, Linker, Resource};
use wasmtime::{Engine, Store};

pub mod advancement;
mod areas;
pub mod args;
mod block_breaking;
pub mod block_entity;
pub mod boss_bar;
pub mod commands;
pub mod common;
mod compiled;
pub mod concurrent_store;
mod containers;
pub mod context;
pub mod datapack;
mod dialog_registry;
pub mod display;
pub mod enchantment;
pub mod entity;
pub mod entity_data;
pub mod events;
pub mod forms;
pub mod gametest;
pub mod generated_packets;
pub mod gui;
pub mod i18n;
pub mod inventory;
pub mod ipc;
mod item_looks;
pub mod item_stack;
pub mod java_dialogs;
pub mod living_entity;
pub mod logging;
pub mod mob;
mod packet_listeners;
mod packet_values;
mod path_finding;
pub mod permission;
mod placeholders;
pub mod player;
pub mod plugin;
pub mod recipe;
mod runtime;
pub mod scheduler;
pub mod scoreboard;
pub mod server;
mod services;
mod solid_boxes;
pub mod state;
pub mod status_effect;
pub mod text;
mod transfer;
pub mod uuid;
pub mod views;
mod voice_chat;
mod walking;
mod websocket;
pub mod world;
pub mod worldgen_worker;

/// The plugin handed to the plugin manager for a loaded wasm plugin.
struct WasmPluginHandle(Arc<WasmPlugin>);

impl CorePlugin for WasmPluginHandle {
    fn on_load(&self, context: Arc<Context>) -> PluginFuture<'_, Result<(), String>> {
        Box::pin(async move {
            runtime::on_load(&self.0, context)
                .await
                .map_err(|error| failure_reason(&error))
                .flatten()
        })
    }

    fn on_unload(&self, context: Arc<Context>) -> PluginFuture<'_, Result<(), String>> {
        Box::pin(async move {
            runtime::on_unload(&self.0, context)
                .await
                .map_err(|error| failure_reason(&error))
                .flatten()
        })
    }

    fn on_ipc_message(
        &self,
        sender: &str,
        message: &[u8],
    ) -> PluginFuture<'_, Result<Vec<u8>, String>> {
        let sender_own = sender.to_owned();
        let message_own = message.to_owned();
        Box::pin(async move {
            runtime::handle_ipc_message(&self.0, &sender_own, &message_own)
                .await
                .map_err(|error| failure_reason(&error))
                .flatten()
        })
    }
}

pub struct WasmPluginLoader {
    links: &'static [LinkFn],
    compiled: Arc<CompiledPlugins>,
    legacy_sync_reentry: LegacySyncReentry,
    task_scheduler: Arc<TaskScheduler>,
}

impl WasmPluginLoader {
    /// Creates a loader. `links` are those of all `puffkin-wasm-link-*` crates.
    #[must_use]
    pub fn new(links: &'static [LinkFn]) -> Self {
        Self {
            links,
            compiled: Arc::default(),
            legacy_sync_reentry: LegacySyncReentry::new(),
            task_scheduler: Arc::new(TaskScheduler::new()),
        }
    }

    /// Looks for compiled plugins in this folder first, which [`compile_plugin`] fills.
    ///
    /// They run without a sandbox, so only whoever runs the server may write to it.
    #[must_use]
    pub fn with_shared_cache(mut self, folder: PathBuf) -> Self {
        self.compiled = Arc::new(CompiledPlugins::with_shared(folder));
        self
    }

    /// Deletes the compiled plugins in `plugins/cache` that no plugin has used since the start.
    pub fn remove_unused_compiled(&self) {
        self.compiled.remove_unused();
    }

    /// Creates a [`NativeWitPluginLoader`] sharing the same cross-plugin reentry policy.
    #[must_use]
    pub fn native_wit_loader(&self) -> NativeWitPluginLoader {
        NativeWitPluginLoader {
            legacy_sync_reentry: self.legacy_sync_reentry.clone(),
            task_scheduler: Arc::new(TaskScheduler::new()),
        }
    }
}

/// Retained by the plugin manager for native WIT plugins.
///
/// Holding a clone of the `libloading::Library` here ensures that on Windows (where
/// `can_unload()` returns `false` and the manager drops the plugin instance while keeping loader
/// data), the DLL is not unloaded via `FreeLibrary`. On platforms that support unloading, the
/// manager calls `unload(data)` which drops this handle alongside the plugin instance.
struct NativeWitLoaderData {
    #[cfg(target_os = "windows")]
    #[expect(
        dead_code,
        reason = "Retained while can_unload() is false so Windows does not call FreeLibrary after PluginManager drops the instance"
    )]
    library: Option<Arc<puffkin_native_wit::libloading::Library>>,
}

/// Loads native (`cdylib`) shared libraries compiled against Puffkin's WIT world via `wit-bindgen`.
pub struct NativeWitPluginLoader {
    legacy_sync_reentry: LegacySyncReentry,
    task_scheduler: Arc<TaskScheduler>,
}

fn is_native_library_path(path: &Path) -> bool {
    let ext = path.extension().unwrap_or_default();
    if cfg!(target_os = "windows") {
        ext.eq_ignore_ascii_case("dll")
    } else if cfg!(target_os = "macos") {
        ext.eq_ignore_ascii_case("dylib")
    } else {
        ext.eq_ignore_ascii_case("so")
    }
}

impl PluginLoader for NativeWitPluginLoader {
    fn load<'a>(&'a self, path: &'a Path) -> PluginLoadFuture<'a> {
        Box::pin(async {
            let path = path.to_owned();
            let spawner = Arc::new(TokioSpawner::new(tokio::runtime::Handle::current()));
            let (plugin, metadata) = runtime::init_native_plugin(
                &path,
                &self.legacy_sync_reentry,
                Arc::clone(&self.task_scheduler),
                spawner,
            )
            .await
            .map_err(|error| LoaderError::WasmInitializationError(Box::new(error)))?;

            #[cfg(target_os = "windows")]
            let library = runtime::native_library(&plugin);

            Ok((
                Arc::new(WasmPluginHandle(plugin)) as Arc<dyn CorePlugin>,
                metadata,
                Box::new(NativeWitLoaderData {
                    #[cfg(target_os = "windows")]
                    library,
                }) as Box<dyn Any + Send + Sync>,
            ))
        })
    }

    fn is_signed(&self, _path: &Path) -> bool {
        // Puffkin has no signature format, so `allow_unsigned = false` rejects these plugins.
        false
    }

    fn can_load(&self, path: &Path) -> bool {
        is_native_library_path(path)
            && puffkin_native_wit::detect_native_wit_world_version(path).is_some()
    }

    fn unload(&self, _data: Box<dyn Any + Send + Sync>) -> PluginUnloadFuture<'_> {
        Box::pin(async { Ok(()) })
    }

    fn can_unload(&self) -> bool {
        !cfg!(target_os = "windows")
    }

    fn on_tick(&self, server: &Arc<Server>) {
        scheduler::tick(&self.task_scheduler, server);
    }
}

impl WasmPluginLoader {
    /// Loads a plugin the server made itself, from the file at `path`.
    pub fn load_made<'a>(&'a self, path: &'a Path, bytes: &'a [u8]) -> PluginLoadFuture<'a> {
        self.load_bytes(path, bytes)
    }

    fn load_bytes<'a>(&'a self, path: &'a Path, bytes: &'a [u8]) -> PluginLoadFuture<'a> {
        Box::pin(async move {
            let spawner = Arc::new(TokioSpawner::new(tokio::runtime::Handle::current()));
            let runtime = PluginRuntime::new(
                path,
                Arc::clone(&self.compiled),
                self.links,
                self.legacy_sync_reentry.clone(),
                Arc::clone(&self.task_scheduler),
                spawner,
            )
            .map_err(|error| LoaderError::WasmInitializationError(Box::new(error)))?;
            let (plugin, metadata) = runtime
                .init_plugin(bytes)
                .await
                .map_err(|error| LoaderError::WasmInitializationError(Box::new(error)))?;

            let data = HashedPluginData::new(bytes, Box::new(()))
                .with_data_pack(plugin::data_pack(bytes).map(<[u8]>::to_vec));

            Ok((
                Arc::new(WasmPluginHandle(plugin)) as Arc<dyn CorePlugin>,
                metadata,
                Box::new(data) as Box<dyn Any + Send + Sync>,
            ))
        })
    }
}

impl PluginLoader for WasmPluginLoader {
    fn load<'a>(&'a self, path: &'a Path) -> PluginLoadFuture<'a> {
        Box::pin(async move {
            let bytes = tokio::fs::read(path).await.map_err(|error| {
                LoaderError::WasmInitializationError(Box::new(PluginInitError::FileReadFailed(
                    error,
                )))
            })?;
            self.load_bytes(path, &bytes).await
        })
    }

    fn is_signed(&self, _path: &Path) -> bool {
        // Puffkin has no signature format, so `allow_unsigned = false` rejects these plugins.
        false
    }

    fn can_load(&self, path: &Path) -> bool {
        let ext = path.extension().unwrap_or_default();

        ext.eq_ignore_ascii_case("wasm")
    }

    fn unload(&self, _data: Box<dyn Any + Send + Sync>) -> PluginUnloadFuture<'_> {
        Box::pin(async { Ok(()) })
    }

    fn can_unload(&self) -> bool {
        true
    }

    fn on_tick(&self, server: &Arc<Server>) {
        scheduler::tick(&self.task_scheduler, server);
    }
}

/// A plugin instance backed either by a Wasmtime component or a native (`cdylib`) WIT library.
pub enum Plugin {
    Wasm(Box<bindings::Plugin>),
    Native(Arc<bindings::native::Plugin<PluginHostState>>),
}

impl Plugin {
    #[must_use]
    pub const fn is_native(&self) -> bool {
        matches!(self, Self::Native(_))
    }

    #[must_use]
    pub fn native_library(&self) -> Option<Arc<puffkin_native_wit::libloading::Library>> {
        match self {
            Self::Wasm(_) => None,
            Self::Native(plugin) => Some(plugin.library()),
        }
    }

    pub fn attach_concurrent_store(
        &self,
        runner: Arc<dyn puffkin_native_wit::ConcurrentStoreRunner<PluginHostState>>,
    ) {
        if let Self::Native(plugin) = self {
            plugin.attach_concurrent_store(runner);
        }
    }

    pub async fn call_init_plugin(
        &self,
        guest: &mut LegacyGuestScope<'_, PluginHostState>,
    ) -> wasmtime::Result<()> {
        match self {
            Self::Wasm(plugin) => guest.call(plugin.func_init_plugin(), ()).await,
            Self::Native(plugin) => {
                let plugin = Arc::clone(plugin);
                guest
                    .call_native_concurrent(move || plugin.call_init_plugin())
                    .await
            }
        }
    }

    pub async fn call_get_metadata(
        &self,
        guest: &mut LegacyGuestScope<'_, PluginHostState>,
    ) -> wasmtime::Result<PluginMetadata> {
        let metadata = match self {
            Self::Wasm(plugin) => {
                guest
                    .call(plugin.puffkin_plugin_metadata().func_get_metadata(), ())
                    .await?
                    .0
            }
            Self::Native(plugin) => {
                let plugin = Arc::clone(plugin);
                guest
                    .call_native_concurrent(move || plugin.call_get_metadata())
                    .await?
            }
        };
        let metadata = PluginMetadata {
            name: metadata.name,
            version: metadata.version,
            authors: metadata.authors,
            description: metadata.description,
            dependencies: metadata.dependencies,
            permissions: metadata.permissions,
        };
        if !metadata.has_valid_name() {
            return Err(PluginInitError::InvalidPluginName(metadata.name).into());
        }
        Ok(metadata)
    }

    pub async fn call_on_load(
        &self,
        guest: &mut LegacyGuestScope<'_, PluginHostState>,
        context: Resource<puffkin::plugin::context::Context>,
    ) -> wasmtime::Result<Result<(), String>> {
        match self {
            Self::Wasm(plugin) => guest
                .call(plugin.func_on_load(), (context,))
                .await
                .map(|(result,)| result),
            Self::Native(plugin) => {
                let plugin = Arc::clone(plugin);
                guest
                    .call_native_concurrent(move || plugin.call_on_load(context))
                    .await
            }
        }
    }

    pub async fn call_on_unload(
        &self,
        guest: &mut LegacyGuestScope<'_, PluginHostState>,
        context: Resource<puffkin::plugin::context::Context>,
    ) -> wasmtime::Result<Result<(), String>> {
        match self {
            Self::Wasm(plugin) => guest
                .call(plugin.func_on_unload(), (context,))
                .await
                .map(|(result,)| result),
            Self::Native(plugin) => {
                let plugin = Arc::clone(plugin);
                guest
                    .call_native_concurrent(move || plugin.call_on_unload(context))
                    .await
            }
        }
    }

    pub async fn call_handle_ipc_message(
        &self,
        guest: &mut LegacyGuestScope<'_, PluginHostState>,
        sender: String,
        message: Vec<u8>,
    ) -> wasmtime::Result<Result<Vec<u8>, String>> {
        match self {
            Self::Wasm(plugin) => {
                let function = *plugin.func_handle_ipc_message().func();
                guest
                    .call_func::<(String, Vec<u8>), (Result<Vec<u8>, String>,)>(
                        function,
                        (sender, message),
                    )
                    .await
                    .map(|(result,)| result)
            }
            Self::Native(plugin) => {
                let plugin = Arc::clone(plugin);
                guest
                    .call_native_concurrent(move || {
                        plugin.call_handle_ipc_message(&sender, &message)
                    })
                    .await
            }
        }
    }

    pub async fn call_handle_task(
        &self,
        guest: &mut LegacyGuestScope<'_, PluginHostState>,
        handler_id: u32,
        server: Resource<puffkin::plugin::server::Server>,
    ) -> wasmtime::Result<()> {
        match self {
            Self::Wasm(plugin) => {
                guest
                    .call(plugin.func_handle_task(), (handler_id, server))
                    .await
            }
            Self::Native(plugin) => {
                let plugin = Arc::clone(plugin);
                guest
                    .call_native_concurrent(move || plugin.call_handle_task(handler_id, server))
                    .await
            }
        }
    }

    pub async fn call_handle_event(
        &self,
        guest: &mut LegacyGuestScope<'_, PluginHostState>,
        handler_id: u32,
        server: Resource<puffkin::plugin::server::Server>,
        event: Resource<puffkin::plugin::event::Event>,
    ) -> wasmtime::Result<()> {
        match self {
            Self::Wasm(plugin) => {
                let function = *plugin.func_handle_event().func();
                guest
                    .call_func::<(
                        u32,
                        Resource<puffkin::plugin::server::Server>,
                        Resource<puffkin::plugin::event::Event>,
                    ), ()>(function, (handler_id, server, event))
                    .await
            }
            Self::Native(plugin) => {
                let plugin = Arc::clone(plugin);
                guest
                    .call_native_concurrent(move || {
                        plugin.call_handle_event(handler_id, server, event)
                    })
                    .await
            }
        }
    }

    pub async fn call_handle_command(
        &self,
        guest: &mut LegacyGuestScope<'_, PluginHostState>,
        handler_id: u32,
        sender: Resource<puffkin::plugin::command::CommandSender>,
        server: Resource<puffkin::plugin::server::Server>,
        args: Resource<puffkin::plugin::command::ConsumedArgs>,
    ) -> wasmtime::Result<Result<i32, puffkin::plugin::command::CommandError>> {
        match self {
            Self::Wasm(plugin) => guest
                .call(
                    plugin.func_handle_command(),
                    (handler_id, sender, server, args),
                )
                .await
                .map(|(result,)| result),
            Self::Native(plugin) => {
                let plugin = Arc::clone(plugin);
                guest
                    .call_native_concurrent(move || {
                        plugin.call_handle_command(handler_id, sender, server, args)
                    })
                    .await
            }
        }
    }

    pub async fn call_handle_command_suggestion(
        &self,
        guest: &mut LegacyGuestScope<'_, PluginHostState>,
        handler_id: u32,
        sender: Resource<puffkin::plugin::command::CommandSender>,
        server: Resource<puffkin::plugin::server::Server>,
        request: puffkin::plugin::command::SuggestionRequest,
    ) -> wasmtime::Result<puffkin::plugin::command::CommandSuggestions> {
        match self {
            Self::Wasm(plugin) => guest
                .call(
                    plugin.func_handle_command_suggestion(),
                    (handler_id, sender, server, request),
                )
                .await
                .map(|(result,)| result),
            Self::Native(plugin) => {
                let plugin = Arc::clone(plugin);
                guest
                    .call_native_concurrent(move || {
                        plugin.call_handle_command_suggestion(handler_id, sender, server, &request)
                    })
                    .await
            }
        }
    }

    pub async fn call_handle_ai_goal_start(
        &self,
        guest: &mut LegacyGuestScope<'_, PluginHostState>,
        goal_id: u32,
        server: Resource<puffkin::plugin::server::Server>,
        entity: Resource<puffkin::plugin::world::Entity>,
    ) -> wasmtime::Result<()> {
        match self {
            Self::Wasm(plugin) => {
                guest
                    .call(
                        plugin.func_handle_ai_goal_start(),
                        (goal_id, server, entity),
                    )
                    .await
            }
            Self::Native(plugin) => {
                let plugin = Arc::clone(plugin);
                guest
                    .call_native_concurrent(move || {
                        plugin.call_handle_ai_goal_start(goal_id, server, entity)
                    })
                    .await
            }
        }
    }

    pub async fn call_handle_ai_goal_tick(
        &self,
        guest: &mut LegacyGuestScope<'_, PluginHostState>,
        goal_id: u32,
        server: Resource<puffkin::plugin::server::Server>,
        entity: Resource<puffkin::plugin::world::Entity>,
    ) -> wasmtime::Result<()> {
        match self {
            Self::Wasm(plugin) => {
                guest
                    .call(plugin.func_handle_ai_goal_tick(), (goal_id, server, entity))
                    .await
            }
            Self::Native(plugin) => {
                let plugin = Arc::clone(plugin);
                guest
                    .call_native_concurrent(move || {
                        plugin.call_handle_ai_goal_tick(goal_id, server, entity)
                    })
                    .await
            }
        }
    }

    pub async fn call_handle_ai_goal_stop(
        &self,
        guest: &mut LegacyGuestScope<'_, PluginHostState>,
        goal_id: u32,
        server: Resource<puffkin::plugin::server::Server>,
        entity: Resource<puffkin::plugin::world::Entity>,
    ) -> wasmtime::Result<()> {
        match self {
            Self::Wasm(plugin) => {
                guest
                    .call(plugin.func_handle_ai_goal_stop(), (goal_id, server, entity))
                    .await
            }
            Self::Native(plugin) => {
                let plugin = Arc::clone(plugin);
                guest
                    .call_native_concurrent(move || {
                        plugin.call_handle_ai_goal_stop(goal_id, server, entity)
                    })
                    .await
            }
        }
    }

    pub async fn call_handle_generate_phase(
        &self,
        guest: &mut LegacyGuestScope<'_, PluginHostState>,
        generator_id: u32,
        phase: puffkin::plugin::world::GenerationPhase,
        buffer: Resource<puffkin::plugin::world::ChunkBuffer>,
    ) -> wasmtime::Result<()> {
        match self {
            Self::Wasm(plugin) => {
                guest
                    .call(
                        plugin.func_handle_generate_phase(),
                        (generator_id, phase, buffer),
                    )
                    .await
            }
            Self::Native(plugin) => {
                let plugin = Arc::clone(plugin);
                guest
                    .call_native_concurrent(move || {
                        plugin.call_handle_generate_phase(generator_id, phase, buffer)
                    })
                    .await
            }
        }
    }
}

fn active_plugin(
    accessor: &Accessor<PluginHostState, HasSelf<PluginHostState>>,
) -> wasmtime::Result<std::sync::Arc<crate::plugin::WasmPlugin>> {
    accessor.with(|mut host| {
        host.get()
            .plugin
            .as_ref()
            .and_then(std::sync::Weak::upgrade)
            .ok_or_else(|| wasmtime::Error::msg("Plugin instance not available"))
    })
}

/// Runs synchronous server work on Tokio's blocking pool without holding a store borrow
///
/// Callbacks from `operation` inherit the active guest call's chain and root admission
/// The reentry depth is checked before the operation is spawned
pub(crate) async fn run_blocking<R: Send + 'static>(
    accessor: &Accessor<PluginHostState, HasSelf<PluginHostState>>,
    operation: impl FnOnce() -> R + Send + 'static,
) -> wasmtime::Result<R> {
    active_plugin(accessor)?
        .store
        .spawn_blocking_in_active_context(operation)
        .await
}

/// Runs a guest callback for synchronous server code.
///
/// Simulation, worldgen and console threads have not entered a Tokio runtime.
pub(crate) fn block_on_callback<F: Future>(runtime: &Handle, callback: F) -> F::Output {
    if Handle::try_current().is_ok() {
        tokio::task::block_in_place(|| runtime.block_on(callback))
    } else {
        runtime.block_on(callback)
    }
}

/// Awaits host work with the active guest call's chain and root admission
///
/// Use this when the operation can call back into plugins so callbacks stay in the same chain
/// The reentry depth is checked before the future is polled
pub(crate) async fn in_active_context<R>(
    accessor: &Accessor<PluginHostState, HasSelf<PluginHostState>>,
    future: impl std::future::Future<Output = R>,
) -> wasmtime::Result<R> {
    active_plugin(accessor)?
        .store
        .in_active_context(async {
            if let Some(writer) = puffkin_plugin_runtime::current_packet_writer() {
                puffkin_core::net::bedrock::scope_packet_writer(writer, future).await
            } else {
                future.await
            }
        })
        .await
}

/// Resource-table access from an [`Accessor`] without holding the store borrow across an
/// `.await`.
pub(crate) trait AccessorExt {
    fn get_res<T: FromResource>(&self, res: &Resource<T>) -> wasmtime::Result<T::Internal>
    where
        T::Internal: Clone;
    fn take_res<T: FromResource>(&self, res: Resource<T>) -> wasmtime::Result<T::Internal>;
    fn add_res<T: FromResource>(&self, item: T::Internal) -> wasmtime::Result<Resource<T>>;
    fn server(&self) -> wasmtime::Result<std::sync::Arc<puffkin_core::server::Server>>;
}

impl AccessorExt for Accessor<PluginHostState, HasSelf<PluginHostState>> {
    fn get_res<T: FromResource>(&self, res: &Resource<T>) -> wasmtime::Result<T::Internal>
    where
        T::Internal: Clone,
    {
        self.with(|mut host| host.get().get(res).cloned())
    }

    fn take_res<T: FromResource>(&self, res: Resource<T>) -> wasmtime::Result<T::Internal> {
        self.with(|mut host| host.get().take(res))
    }

    fn add_res<T: FromResource>(&self, item: T::Internal) -> wasmtime::Result<Resource<T>> {
        self.with(|mut host| host.get().add(item))
    }

    fn server(&self) -> wasmtime::Result<std::sync::Arc<puffkin_core::server::Server>> {
        self.with(|mut host| host.get().require_server().cloned())
    }
}

/// Server access for synchronous host imports, which work on the host state directly instead of
/// through an [`Accessor`].
pub(crate) trait RequireServer {
    /// Borrows the server, failing if the host state has none set.
    fn require_server(&self) -> wasmtime::Result<&std::sync::Arc<puffkin_core::server::Server>>;
}

impl RequireServer for PluginHostState {
    fn require_server(&self) -> wasmtime::Result<&std::sync::Arc<puffkin_core::server::Server>> {
        self.server
            .as_ref()
            .ok_or_else(|| wasmtime::Error::msg("Server not available"))
    }
}

/// Locking for a standard [`Mutex`](std::sync::Mutex) that ignores poisoning.
///
/// Returns the guard even after a panic has poisoned the mutex
/// The protected data is left as the panicking thread left it, with no validation or repair
pub(crate) trait LockIgnorePoison {
    type Guard<'a>
    where
        Self: 'a;

    /// Locks the mutex, taking the guard out of the poison error if it was poisoned.
    fn lock_ignore_poison(&self) -> Self::Guard<'_>;
}

impl<T: ?Sized> LockIgnorePoison for std::sync::Mutex<T> {
    type Guard<'a>
        = std::sync::MutexGuard<'a, T>
    where
        Self: 'a;

    fn lock_ignore_poison(&self) -> Self::Guard<'_> {
        self.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl<T: Publish> LockIgnorePoison for PublishedMutex<T> {
    type Guard<'a>
        = PublishingGuard<'a, T>
    where
        Self: 'a;

    fn lock_ignore_poison(&self) -> Self::Guard<'_> {
        self.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// Locking for a standard [`RwLock`](std::sync::RwLock) that ignores poisoning, see
/// [`LockIgnorePoison`].
pub(crate) trait RwLockIgnorePoison<T: ?Sized> {
    /// Takes a read lock, taking the guard out of the poison error if it was poisoned.
    fn read_ignore_poison(&self) -> std::sync::RwLockReadGuard<'_, T>;

    /// Takes a write lock, taking the guard out of the poison error if it was poisoned.
    fn write_ignore_poison(&self) -> std::sync::RwLockWriteGuard<'_, T>;
}

impl<T: ?Sized> RwLockIgnorePoison<T> for std::sync::RwLock<T> {
    fn read_ignore_poison(&self) -> std::sync::RwLockReadGuard<'_, T> {
        self.read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn write_ignore_poison(&self) -> std::sync::RwLockWriteGuard<'_, T> {
        self.write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

mod resource_with {
    use super::puffkin::plugin;
    use crate::{
        args::ConsumedArgsResource,
        events::SharedEvent,
        state::{
            ChunkBuffer, FromResource, InventoryProvider, ScoreboardProvider, WasmCommand,
            WasmCommandNode,
        },
    };
    use puffkin_core::{
        command::CommandSender,
        entity::{EntityBase, player::Player},
        plugin::{Context, api::gui::PluginGui},
        server::{RecipeManager, Server},
        world::World,
    };
    use puffkin_util::text::TextComponent;
    use std::sync::Arc;
    use tokio::sync::Mutex;

    impl FromResource for plugin::server::Server {
        type Internal = Arc<Server>;
    }
    impl FromResource for plugin::context::Context {
        type Internal = Arc<Context>;
    }
    impl FromResource for plugin::player::Player {
        type Internal = Arc<Player>;
    }
    impl FromResource for plugin::player::JavaPlayer {
        type Internal = Arc<Player>;
    }
    impl FromResource for plugin::player::BedrockPlayer {
        type Internal = Arc<Player>;
    }
    impl FromResource for plugin::world::Entity {
        type Internal = Arc<dyn EntityBase>;
    }
    impl FromResource for plugin::world::World {
        type Internal = Arc<World>;
    }
    impl FromResource for plugin::world::Chunk {
        type Internal = crate::state::PluginChunk;
    }
    impl FromResource for plugin::world::WorldBorder {
        type Internal = Arc<World>;
    }

    impl FromResource for plugin::scoreboard::Scoreboard {
        type Internal = ScoreboardProvider;
    }
    impl FromResource for plugin::scoreboard::BedrockScoreboard {
        type Internal = Arc<Player>;
    }
    impl FromResource for plugin::scoreboard::Sidebar {
        type Internal = Arc<puffkin_core::entity::player::sidebar::Sidebar>;
    }
    impl FromResource for plugin::gui::Gui {
        type Internal = Arc<Mutex<PluginGui>>;
    }
    impl FromResource for plugin::boss_bar::BossBar {
        type Internal = Arc<crate::boss_bar::PluginBossBarHandle>;
    }
    impl FromResource for plugin::text::TextComponent {
        type Internal = TextComponent;
    }
    impl FromResource for plugin::command::Command {
        type Internal = WasmCommand;
    }
    impl FromResource for plugin::command::CommandSender {
        type Internal = CommandSender;
    }
    impl FromResource for plugin::command::ConsumedArgs {
        type Internal = ConsumedArgsResource;
    }
    impl FromResource for plugin::command::CommandNode {
        type Internal = WasmCommandNode;
    }
    impl FromResource for plugin::item_stack::ItemStack {
        type Internal = Arc<Mutex<puffkin_data::item_stack::ItemStack>>;
    }
    impl FromResource for plugin::recipe::RecipeManager {
        type Internal = Arc<RecipeManager>;
    }
    impl FromResource for plugin::enchantments::EnchantmentManager {
        type Internal = Arc<Server>;
    }
    impl FromResource for plugin::server::OpManager {
        type Internal = Arc<Server>;
    }
    impl FromResource for plugin::server::BanManager {
        type Internal = Arc<Server>;
    }
    impl FromResource for plugin::server::WhitelistManager {
        type Internal = Arc<Server>;
    }
    impl FromResource for plugin::server::DatapackManager {
        type Internal = Arc<Server>;
    }

    #[allow(clippy::wildcard_imports)]
    mod block_entities {
        use super::super::puffkin::plugin;
        use crate::state::{ContainerBlockEntity, FromResource};
        use puffkin_core::block::entities::*;
        use std::sync::Arc;

        impl FromResource for plugin::block_entity::BlockEntity {
            type Internal = Arc<dyn BlockEntity>;
        }
        impl FromResource for plugin::block_entity::BannerBlockEntity {
            type Internal = Arc<banner::BannerBlockEntity>;
        }
        impl FromResource for plugin::block_entity::BarrelBlockEntity {
            type Internal = Arc<barrel::BarrelBlockEntity>;
        }
        impl FromResource for plugin::block_entity::BeaconBlockEntity {
            type Internal = Arc<beacon::BeaconBlockEntity>;
        }
        // Beds have no block entity any more, so no plugin gets one of these.
        impl FromResource for plugin::block_entity::BedBlockEntity {
            type Internal = Arc<dyn BlockEntity>;
        }
        impl FromResource for plugin::block_entity::BeehiveBlockEntity {
            type Internal = Arc<beehive::BeehiveBlockEntity>;
        }
        impl FromResource for plugin::block_entity::BellBlockEntity {
            type Internal = Arc<bell::BellBlockEntity>;
        }
        impl FromResource for plugin::block_entity::BlastingFurnaceBlockEntity {
            type Internal = Arc<blasting_furnace::BlastingFurnaceBlockEntity>;
        }
        impl FromResource for plugin::block_entity::BrewingStandBlockEntity {
            type Internal = Arc<brewing_stand::BrewingStandBlockEntity>;
        }
        impl FromResource for plugin::block_entity::BrushableBlockBlockEntity {
            type Internal = Arc<brushable_block::BrushableBlockBlockEntity>;
        }
        impl FromResource for plugin::block_entity::CalibratedSculkSensorBlockEntity {
            type Internal = Arc<calibrated_sculk_sensor::CalibratedSculkSensorBlockEntity>;
        }
        impl FromResource for plugin::block_entity::CampfireBlockEntity {
            type Internal = Arc<campfire::CampfireBlockEntity>;
        }
        impl FromResource for plugin::block_entity::ChestBlockEntity {
            type Internal = Arc<chest::ChestBlockEntity>;
        }
        impl FromResource for plugin::block_entity::ChiseledBookshelfBlockEntity {
            type Internal = Arc<chiseled_bookshelf::ChiseledBookshelfBlockEntity>;
        }
        impl FromResource for plugin::block_entity::CommandBlockEntity {
            type Internal = Arc<command_block::CommandBlockEntity>;
        }
        impl FromResource for plugin::block_entity::ComparatorBlockEntity {
            type Internal = Arc<comparator::ComparatorBlockEntity>;
        }
        impl FromResource for plugin::block_entity::ConduitBlockEntity {
            type Internal = Arc<conduit::ConduitBlockEntity>;
        }
        impl FromResource for plugin::block_entity::CopperGolemStatueBlockEntity {
            type Internal = Arc<copper_golem_statue::CopperGolemStatueBlockEntity>;
        }
        impl FromResource for plugin::block_entity::CrafterBlockEntity {
            type Internal = Arc<crafter::CrafterBlockEntity>;
        }
        impl FromResource for plugin::block_entity::CreakingHeartBlockEntity {
            type Internal = Arc<creaking_heart::CreakingHeartBlockEntity>;
        }
        impl FromResource for plugin::block_entity::DaylightDetectorBlockEntity {
            type Internal = Arc<daylight_detector::DaylightDetectorBlockEntity>;
        }
        impl FromResource for plugin::block_entity::DecoratedPotBlockEntity {
            type Internal = Arc<decorated_pot::DecoratedPotBlockEntity>;
        }
        impl FromResource for plugin::block_entity::DispenserBlockEntity {
            type Internal = Arc<dispenser::DispenserBlockEntity>;
        }
        impl FromResource for plugin::block_entity::DropperBlockEntity {
            type Internal = Arc<dropper::DropperBlockEntity>;
        }
        impl FromResource for plugin::block_entity::EnchantingTableBlockEntity {
            type Internal = Arc<enchanting_table::EnchantingTableBlockEntity>;
        }
        impl FromResource for plugin::block_entity::EnderChestBlockEntity {
            type Internal = Arc<ender_chest::EnderChestBlockEntity>;
        }
        impl FromResource for plugin::block_entity::EndGatewayBlockEntity {
            type Internal = Arc<end_gateway::EndGatewayBlockEntity>;
        }
        impl FromResource for plugin::block_entity::EndPortalBlockEntity {
            type Internal = Arc<end_portal::EndPortalBlockEntity>;
        }
        impl FromResource for plugin::block_entity::FurnaceBlockEntity {
            type Internal = Arc<furnace::FurnaceBlockEntity>;
        }
        impl FromResource for plugin::block_entity::HangingSignBlockEntity {
            type Internal = Arc<hanging_sign::HangingSignBlockEntity>;
        }
        impl FromResource for plugin::block_entity::HopperBlockEntity {
            type Internal = Arc<hopper::HopperBlockEntity>;
        }
        impl FromResource for plugin::block_entity::JigsawBlockEntity {
            type Internal = Arc<jigsaw_block::JigsawBlockEntity>;
        }
        impl FromResource for plugin::block_entity::JukeboxBlockEntity {
            type Internal = Arc<jukebox::JukeboxBlockEntity>;
        }
        impl FromResource for plugin::block_entity::LecternBlockEntity {
            type Internal = Arc<lectern::LecternBlockEntity>;
        }
        impl FromResource for plugin::block_entity::MapBlockEntity {
            type Internal = Arc<map::MapBlockEntity>;
        }
        impl FromResource for plugin::block_entity::MobSpawnerBlockEntity {
            type Internal = Arc<mob_spawner::MobSpawnerBlockEntity>;
        }
        impl FromResource for plugin::block_entity::PistonBlockEntity {
            type Internal = Arc<piston::PistonBlockEntity>;
        }
        impl FromResource for plugin::block_entity::PotentSulfurBlockEntity {
            type Internal = Arc<potent_sulfur::PotentSulfurBlockEntity>;
        }
        impl FromResource for plugin::block_entity::SculkCatalystBlockEntity {
            type Internal = Arc<sculk_catalyst::SculkCatalystBlockEntity>;
        }
        impl FromResource for plugin::block_entity::SculkSensorBlockEntity {
            type Internal = Arc<sculk_sensor::SculkSensorBlockEntity>;
        }
        impl FromResource for plugin::block_entity::SculkShriekerBlockEntity {
            type Internal = Arc<sculk_shrieker::SculkShriekerBlockEntity>;
        }
        impl FromResource for plugin::block_entity::ShelfBlockEntity {
            type Internal = Arc<shelf::ShelfBlockEntity>;
        }
        impl FromResource for plugin::block_entity::ShulkerBoxBlockEntity {
            type Internal = Arc<shulker_box::ShulkerBoxBlockEntity>;
        }
        impl FromResource for plugin::block_entity::SignBlockEntity {
            type Internal = Arc<sign::SignBlockEntity>;
        }
        impl FromResource for plugin::block_entity::SkullBlockEntity {
            type Internal = Arc<skull::SkullBlockEntity>;
        }
        impl FromResource for plugin::block_entity::SmokerBlockEntity {
            type Internal = Arc<smoker::SmokerBlockEntity>;
        }
        impl FromResource for plugin::block_entity::StructureBlockBlockEntity {
            type Internal = Arc<structure_block::StructureBlockBlockEntity>;
        }
        impl FromResource for plugin::block_entity::TestBlockBlockEntity {
            type Internal = Arc<test_block::TestBlockBlockEntity>;
        }
        impl FromResource for plugin::block_entity::TestInstanceBlockBlockEntity {
            type Internal = Arc<test_instance_block::TestInstanceBlockBlockEntity>;
        }
        impl FromResource for plugin::block_entity::TrappedChestBlockEntity {
            type Internal = Arc<trapped_chest::TrappedChestBlockEntity>;
        }
        impl FromResource for plugin::block_entity::TrialSpawnerBlockEntity {
            type Internal = Arc<trial_spawner::TrialSpawnerBlockEntity>;
        }
        impl FromResource for plugin::block_entity::VaultBlockEntity {
            type Internal = Arc<vault::VaultBlockEntity>;
        }
        impl FromResource for plugin::block_entity::ContainerBlockEntity {
            type Internal = ContainerBlockEntity;
        }
    }

    impl FromResource for plugin::inventory::Inventory {
        type Internal = InventoryProvider;
    }
    impl FromResource for plugin::inventory::PlayerInventory {
        type Internal = Arc<Player>;
    }
    impl FromResource for plugin::entity::LivingEntity {
        type Internal = Arc<dyn EntityBase>;
    }
    impl FromResource for plugin::entity::Mob {
        type Internal = Arc<dyn EntityBase>;
    }

    impl FromResource for plugin::display::DisplayEntity {
        type Internal = Arc<dyn EntityBase>;
    }
    impl FromResource for plugin::display::BlockDisplayEntity {
        type Internal = Arc<puffkin_core::entity::decoration::display::BlockDisplayEntity>;
    }
    impl FromResource for plugin::display::ItemDisplayEntity {
        type Internal = Arc<puffkin_core::entity::decoration::display::ItemDisplayEntity>;
    }
    impl FromResource for plugin::display::TextDisplayEntity {
        type Internal = Arc<puffkin_core::entity::decoration::display::TextDisplayEntity>;
    }
    impl FromResource for plugin::display::InteractionEntity {
        type Internal = Arc<puffkin_core::entity::interaction::InteractionEntity>;
    }

    impl FromResource for plugin::world::ChunkBuffer {
        type Internal = ChunkBuffer;
    }

    impl FromResource for plugin::event::Event {
        type Internal = SharedEvent;
    }
    impl FromResource for plugin::containers::ContainerKind {
        type Internal = crate::containers::KindBuilder;
    }
    impl FromResource for plugin::containers::PlacedContainer {
        type Internal = crate::containers::Placed;
    }
    impl FromResource for plugin::solid_boxes::SolidBoxes {
        type Internal = Arc<puffkin_core::world::solid_boxes::SolidBoxes>;
    }
    impl FromResource for plugin::websocket::Websocket {
        type Internal = Arc<crate::websocket::Connection>;
    }
}

impl puffkin::plugin::java_packets::Host for PluginHostState {}
impl puffkin::plugin::bedrock_packets::Host for PluginHostState {}
impl puffkin::plugin::data_components::Host for PluginHostState {}
impl puffkin::plugin::enchantments::Host for PluginHostState {}
impl puffkin::plugin::biomes::Host for PluginHostState {}
impl puffkin::plugin::attributes::Host for PluginHostState {}
impl puffkin::plugin::advancement::Host for PluginHostState {}
impl puffkin::plugin::damage_types::Host for PluginHostState {}
impl puffkin::plugin::screens::Host for PluginHostState {}
impl puffkin::plugin::statistics::Host for PluginHostState {}
impl puffkin::plugin::game_rules::Host for PluginHostState {}
impl puffkin::plugin::game_events::Host for PluginHostState {}
impl puffkin::plugin::potions::Host for PluginHostState {}
impl puffkin::plugin::entity_statuses::Host for PluginHostState {}

/// Adds host functions to the linker of Wasm plugins.
///
/// Wasmtime has glue for each of the roughly 2000 functions, and rustc compiles all glue of a crate
/// on one core. The largest interfaces are therefore linked by crates of their own,
/// `puffkin-wasm-link-*`, which compile at the same time as this one.
pub type LinkFn = fn(&mut Linker<PluginHostState>) -> wasmtime::Result<()>;

/// Defines a [`LinkFn`] called `link` for interfaces of the plugin WIT.
#[macro_export]
macro_rules! link_interfaces {
    ($($interface:ident),+ $(,)?) => {
        pub fn link(
            linker: &mut ::wasmtime::component::Linker<$crate::state::PluginHostState>,
        ) -> ::wasmtime::Result<()> {
            $($crate::puffkin::plugin::$interface::add_to_linker::<
                _,
                ::wasmtime::component::HasSelf<_>,
            >(linker, |state: &mut $crate::state::PluginHostState| state)?;)+
            Ok(())
        }
    };
}

link_interfaces!(
    advancement,
    areas,
    attributes,
    bedrock_packets,
    biomes,
    block_breaking,
    boss_bar,
    command,
    common,
    containers,
    context,
    damage_types,
    data_components,
    datapack,
    dialog_registry,
    display,
    enchantments,
    entity,
    entity_statuses,
    entity_types,
    forms,
    game_events,
    game_rules,
    gui,
    i18n,
    inventory,
    ipc,
    item_looks,
    item_stack,
    java_dialogs,
    java_packets,
    logging,
    packet_listeners,
    particles,
    path_finding,
    permission,
    placeholders,
    potions,
    recipe,
    scheduler,
    scoreboard,
    screens,
    services,
    solid_boxes,
    sounds,
    statistics,
    status_effect,
    text,
    transfer,
    uuid,
    voice_chat,
    walking,
    websocket,
);

pub fn prepare_plugin(
    instance_pre: &InstancePre<PluginHostState>,
) -> wasmtime::Result<PluginPre<PluginHostState>> {
    PluginPre::new(instance_pre.clone())
}

/// Loads a native (`cdylib`) WIT plugin library and allocates its backing Wasmtime `Store`.
///
/// The caller must start the returned `Store`, attach a
/// [`puffkin_native_wit::ConcurrentStoreRunner`] via [`Plugin::attach_concurrent_store`], and then
/// invoke [`Plugin::call_init_plugin`] and [`Plugin::call_get_metadata`].
pub fn load_native_plugin(
    engine: &Engine,
    path: &Path,
) -> Result<(Plugin, Store<PluginHostState>), PluginInitError> {
    let store = Store::new(engine, PluginHostState::new());
    // SAFETY: Native WIT shared libraries are explicitly placed in the server's `plugins/`
    // directory by the server operator and validated against the host WIT world metadata.
    let plugin = unsafe { bindings::native::Plugin::new(path) }
        .map_err(PluginInitError::InstantiationFailed)?;
    Ok((Plugin::Native(Arc::new(plugin)), store))
}

pub async fn init_plugin(
    engine: &Engine,
    plugin_pre: PluginPre<PluginHostState>,
    legacy_sync_reentry: &LegacySyncReentry,
    cache_dir: &std::path::Path,
) -> Result<(Plugin, Store<PluginHostState>, PluginMetadata), PluginInitError> {
    let mut store = Store::new(
        engine,
        PluginHostState {
            cache_dir: Some(cache_dir.join("worldgen")),
            ..PluginHostState::new()
        },
    );
    store.limiter(|state| &mut state.limits);
    ComputeLimit::default().apply(&mut store);
    let plugin = legacy_sync_reentry
        .scope_bootstrap(plugin_pre.instantiate_async(&mut store))
        .await
        .map_err(PluginInitError::InstantiationFailed)?;

    store
        .run_concurrent(async |accessor| {
            legacy_sync_reentry
                .scope_bootstrap(plugin.call_init_plugin(accessor))
                .await
        })
        .await
        .map_err(PluginInitError::CallInitPluginFailed)?
        .map_err(PluginInitError::CallInitPluginFailed)?;

    let metadata = store
        .run_concurrent(async |accessor| {
            legacy_sync_reentry
                .scope_bootstrap(plugin.puffkin_plugin_metadata().call_get_metadata(accessor))
                .await
        })
        .await
        .map_err(PluginInitError::CallGetMetadataFailed)?
        .map_err(PluginInitError::CallGetMetadataFailed)?;

    let metadata = PluginMetadata {
        name: metadata.name,
        version: metadata.version,
        authors: metadata.authors,
        description: metadata.description,
        dependencies: metadata.dependencies,
        permissions: metadata.permissions,
    };
    if !metadata.has_valid_name() {
        return Err(PluginInitError::InvalidPluginName(metadata.name));
    }

    store
        .data_mut()
        .permissions
        .clone_from(&metadata.permissions);

    Ok((Plugin::Wasm(Box::new(plugin)), store, metadata))
}

#[cfg(test)]
mod tests {
    use super::WasmPluginLoader;
    use crate::generated_packets::{clientbound_java_any_to_wit, serialize_java_packet};
    use crate::puffkin::plugin::java_packets::{CSetBlockDestroyStage, ClientboundPacket};
    use puffkin_core::plugin::loader::PluginLoader;
    use puffkin_protocol::VarInt;
    use puffkin_protocol::java::client::play::CSetBlockDestroyStage as ProtocolCSetBlockDestroyStage;
    use puffkin_util::math::position::BlockPos;
    use puffkin_util::version::JavaMinecraftVersion;

    #[test]
    fn rejects_missing_particle_options() {
        use crate::puffkin::plugin::java_packets::CParticle;
        use puffkin_data::particle::Particle;

        let packet = ClientboundPacket::CParticle(CParticle {
            force_spawn: false,
            important: false,
            position: (0.0, 0.0, 0.0),
            offset: (0.0, 0.0, 0.0),
            max_speed: 0.0,
            particle_count: 1,
            particle_id: i32::from(Particle::Trail.to_id()),
            data: Vec::new(),
        });
        assert!(serialize_java_packet(&packet, JavaMinecraftVersion::V_26_4).is_none());
    }

    #[test]
    fn serializes_destroy_stage() {
        for destroy_stage in -1..=9 {
            let packet = ClientboundPacket::CSetBlockDestroyStage(CSetBlockDestroyStage {
                entity_id: 1,
                location: (0, 64, 0),
                destroy_stage,
            });

            let bytes = serialize_java_packet(&packet, JavaMinecraftVersion::V_26_4);
            assert_eq!(
                bytes.as_ref().and_then(|bytes| bytes.last()),
                Some(&(destroy_stage as u8))
            );
        }
    }

    #[test]
    fn converts_negative_destroy_stage_to_wit() {
        let packet = ProtocolCSetBlockDestroyStage {
            entity_id: VarInt(1),
            location: BlockPos::new(0, 64, 0),
            destroy_stage: -1,
        };

        assert!(matches!(
            clientbound_java_any_to_wit(&packet),
            Some(ClientboundPacket::CSetBlockDestroyStage(
                CSetBlockDestroyStage {
                    destroy_stage: -1,
                    ..
                }
            ))
        ));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn callbacks_run_with_and_without_an_entered_runtime() {
        async fn callback() -> u32 {
            tokio::spawn(async { 42 }).await.expect("spawned task")
        }

        let runtime = tokio::runtime::Handle::current();
        assert_eq!(super::block_on_callback(&runtime, callback()), 42);
        let simulation_thread =
            std::thread::spawn(move || super::block_on_callback(&runtime, callback()));
        assert_eq!(simulation_thread.join().expect("callback"), 42);
    }

    #[test]
    fn native_wit_loader_ignores_wasm_and_non_wit_shared_libraries() {
        let dir = tempfile::tempdir().expect("tempdir");
        let wasm_path = dir.path().join("demo.wasm");
        std::fs::write(&wasm_path, b"not a wasm component").expect("write wasm");

        let native_ext = if cfg!(target_os = "windows") {
            "dll"
        } else if cfg!(target_os = "macos") {
            "dylib"
        } else {
            "so"
        };
        let non_wit_lib = dir.path().join(format!("legacy.{native_ext}"));
        std::fs::write(&non_wit_lib, b"not an elf/pe/macho library").expect("write dummy lib");

        let wasm_loader = WasmPluginLoader::new(&[]);
        let native_wit_loader = wasm_loader.native_wit_loader();

        assert!(wasm_loader.can_load(&wasm_path));
        assert!(!wasm_loader.can_load(&non_wit_lib));
        assert!(!native_wit_loader.can_load(&wasm_path));
        assert!(!native_wit_loader.can_load(&non_wit_lib));
    }
}
