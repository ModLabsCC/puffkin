use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc, OnceLock, PoisonError, RwLock,
        atomic::{AtomicBool, Ordering},
    },
};

use crate::{
    LoggerOption,
    command::client_suggestions,
    custom_container::ContainerKind,
    entity::player::Player,
    net::ClientPlatform,
    plugin::{
        DynEventHandler, EventRoHandler, EventRwHandler, PluginManager, PluginMetadata,
        TypedEventBackgroundHandler, TypedEventRoHandler, TypedEventRwHandler,
        item_looks::{ItemLookHandler, ItemLookRequest},
        placeholders::{PlaceholderHandler, PlaceholderRequest},
    },
    plugin_log,
    server::Server,
};
use puffkin_util::{
    PermissionLvl,
    permission::{Permission, PermissionManager},
};
use tokio::task::JoinHandle;
use tracing::Level;

use tracing_subscriber::{fmt, layer::SubscriberExt, util::SubscriberInitExt};

use super::{EventPriority, Payload, tasks::PluginTasks};

/// The `Context` struct represents the context of a plugin, containing metadata,
/// a server reference, and event handlers.
///
/// # Fields
/// - `metadata`: Metadata of the plugin.
/// - `server`: A reference to the server on which the plugin operates.
/// - `handlers`: A map of event handlers, wrapped in `ArcSwap` for lock-free read access across threads.
#[repr(C)]
pub struct Context {
    metadata: PluginMetadata,
    pub server: Arc<Server>,
    pub plugin_manager: Arc<PluginManager>,
    pub permission_manager: Arc<PermissionManager>,
    pub logger: Arc<OnceLock<LoggerOption>>,
    /// Set when unload starts: handlers, services and loaders are refused from then on.
    closed: AtomicBool,
    /// Set by a command registration: the tree keeps its code for good.
    commands: AtomicBool,
    /// Set before unload's last sweep, after `on_unload`: commands and permissions are refused.
    /// A lock: sealing waits for a permission registration that is under way.
    sealed: RwLock<bool>,
    /// Stopped by the seal, so `on_unload` can still wait for some.
    tasks: PluginTasks,
}
impl Context {
    /// Creates a new instance of `Context`.
    ///
    /// # Arguments
    /// - `metadata`: The metadata of the plugin.
    /// - `server`: A reference to the server.
    /// - `handlers`: A collection containing the event handlers.
    ///
    /// # Returns
    /// A new instance of `Context`.
    #[must_use]
    pub fn new(
        metadata: PluginMetadata,
        server: Arc<Server>,
        plugin_manager: Arc<PluginManager>,
        logger: Arc<OnceLock<LoggerOption>>,
    ) -> Self {
        let permission_manager = server.permission_manager.clone();
        Self {
            metadata,
            server,
            plugin_manager,
            permission_manager,
            logger,
            closed: AtomicBool::new(false),
            commands: AtomicBool::new(false),
            sealed: RwLock::new(false),
            tasks: PluginTasks::default(),
        }
    }

    /// Refuses further handlers, services and loaders, set before unload takes them off.
    pub(crate) fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
    }

    #[must_use]
    pub(crate) fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    /// Refuses further commands and permissions, set before unload's last sweep of them.
    /// Stops the plugin's tasks.
    pub(crate) fn seal(&self) {
        *self.sealed.write().unwrap_or_else(PoisonError::into_inner) = true;
        self.tasks.stop();
    }

    /// Library must stay loaded: a task still runs its code.
    pub(crate) fn has_tasks(&self) -> bool {
        !self.tasks.is_empty()
    }

    #[must_use]
    pub fn is_sealed(&self) -> bool {
        *self.sealed.read().unwrap_or_else(PoisonError::into_inner)
    }

    /// Library must stay loaded: the command tree holds its code.
    pub(crate) fn mark_commands(&self) {
        self.commands.store(true, Ordering::SeqCst);
    }

    #[must_use]
    pub(crate) fn has_commands(&self) -> bool {
        self.commands.load(Ordering::SeqCst)
    }

    #[must_use]
    pub const fn get_metadata(&self) -> &PluginMetadata {
        &self.metadata
    }

    /// Retrieves the data folder path for the plugin, creating it if it does not exist.
    ///
    /// # Returns
    /// A string representing the path to the data folder.
    #[must_use]
    pub fn get_data_folder(&self) -> PathBuf {
        let path = Path::new("plugins").join("data").join(&self.metadata.name);
        if !path.exists() {
            let _ = fs::create_dir_all(&path);
        }
        path
    }

    /// Asynchronously retrieves a player by their name.
    ///
    /// # Arguments
    /// - `player_name`: The name of the player to retrieve.
    ///
    /// # Returns
    /// An optional reference to the player if found, or `None` if not.
    #[must_use]
    pub fn get_player_by_name(&self, player_name: &str) -> Option<Arc<Player>> {
        self.server.get_player_by_name(player_name)
    }

    /// Registers a service with the plugin context.
    ///
    /// This method allows you to associate a service instance with a given name,
    /// making it available for retrieval by plugins or other components.
    /// The service must be wrapped in an `Arc` and implement `Payload`.
    ///
    /// # Arguments
    ///
    /// * `name` - The unique name to register the service under.
    /// * `service` - The service instance to register, wrapped in an `Arc`.
    ///
    /// # Example
    ///
    /// ```ignore
    /// context.register_service("my_service", Arc::new(MyService::new())).await;
    /// ```
    pub async fn register_service<N: Into<String>, T: Payload + 'static>(
        &self,
        name: N,
        service: Arc<T>,
    ) {
        // Owner recorded: unloading it takes the service off again
        let service = crate::plugin::Service {
            owner: self.metadata.name.clone(),
            payload: service,
        };
        let mut services = self.plugin_manager.services.write().await;
        // Checked under the sweep's lock: no insert can land after it
        if self.is_closed() {
            return;
        }
        services.insert(name.into(), service);
    }

    /// Admits these Java client versions for this plugin, replacing its earlier set.
    pub fn register_java_versions(
        &self,
        versions: impl IntoIterator<Item = puffkin_util::version::JavaMinecraftVersion>,
    ) {
        self.plugin_manager
            .java_versions
            .register_if(&self.metadata.name, versions, || !self.is_closed());
    }

    /// Admits these Bedrock protocol numbers for this plugin, replacing its earlier set.
    pub fn register_bedrock_versions(&self, protocols: impl IntoIterator<Item = u32>) {
        self.plugin_manager
            .bedrock_versions
            .register_if(&self.metadata.name, protocols, || !self.is_closed());
    }

    /// Retrieves a registered service by name and type.
    ///
    /// This method attempts to fetch a service previously registered under the given name,
    /// and downcasts it to the requested type using name-based type checking.
    /// Returns `Some(Arc<T>)` if the service exists and the type matches, or `None` otherwise.
    ///
    /// This method is safe to use across compilation boundaries as it uses string-based
    /// type identification instead of `TypeId`.
    ///
    /// # Arguments
    ///
    /// * `name` - The name of the service to retrieve.
    ///
    /// # Returns
    ///
    /// An `Option<Arc<T>>` containing the service if found and type matches, or `None`.
    ///
    /// # Example
    ///
    /// ```ignore
    /// if let Some(service) = context.get_service::<MyService>("my_service").await {
    ///     // Use the service
    /// }
    /// ```
    pub async fn get_service<T: Payload + 'static>(&self, name: &str) -> Option<Arc<T>> {
        let services = self.plugin_manager.services.read().await;
        let service = Arc::clone(services.get(name)?);
        <dyn Payload>::downcast_arc::<T>(service)
    }

    /// Registers a new command to the server with a specified permission level.
    ///
    /// # Arguments
    /// - `node`: The command node to register.
    /// - `permission`: The permission level required to execute the command.
    pub fn register_command<P: Into<String>>(
        &self,
        node: impl Into<crate::command::node::detached::CommandDetachedNode>,
        permission: P,
    ) {
        let permission = permission.into();

        let full_permission_node = if permission.contains(':') {
            permission
        } else {
            format!("{}:{permission}", self.metadata.name)
        };

        let mut node = node.into();
        node.meta.source = Some(self.metadata.name.clone());
        node.owned
            .requirements
            .0
            .push(crate::command::node::Requirement(Arc::new(move |source| {
                source.has_permission(&full_permission_node)
            })));

        self.server.command_dispatcher.rcu(|dispatcher| {
            // Checked per attempt: an rcu that lost to the sweep sees the flag on retry
            if self.is_sealed() {
                return Arc::clone(dispatcher);
            }
            self.mark_commands();
            let mut new_dispatcher = (**dispatcher).clone();
            new_dispatcher.register(node.clone());
            Arc::new(new_dispatcher)
        });

        self.reload_commands_for_everyone();
    }

    /// Registers a new command with aliases to the server with a specified permission level.
    pub fn register_command_with_aliases<P: Into<String>>(
        &self,
        node: impl Into<crate::command::node::detached::CommandDetachedNode>,
        aliases: &[String],
        permission: P,
    ) {
        let permission = permission.into();

        let full_permission_node = if permission.contains(':') {
            permission
        } else {
            format!("{}:{permission}", self.metadata.name)
        };

        let mut node = node.into();
        node.meta.source = Some(self.metadata.name.clone());
        node.owned
            .requirements
            .0
            .push(crate::command::node::Requirement(Arc::new(move |source| {
                source.has_permission(&full_permission_node)
            })));

        self.server.command_dispatcher.rcu(|dispatcher| {
            // Checked per attempt: an rcu that lost to the sweep sees the flag on retry
            if self.is_sealed() {
                return Arc::clone(dispatcher);
            }
            self.mark_commands();
            let mut new_dispatcher = (**dispatcher).clone();
            new_dispatcher.register_with_aliases(node.clone(), aliases);
            Arc::new(new_dispatcher)
        });

        self.reload_commands_for_everyone();
    }

    /// Unregisters a command from the server.
    ///
    /// # Arguments
    /// - `name`: The name of the command to unregister.
    pub fn unregister_command(&self, name: &str) {
        self.server.command_dispatcher.rcu(|dispatcher| {
            let mut new_dispatcher = (**dispatcher).clone();
            new_dispatcher.deactivate_plugin_command_and_aliases(name);
            Arc::new(new_dispatcher)
        });

        self.reload_commands_for_everyone();
    }

    /// Takes back what this plugin added to the server, except for its event handlers.
    pub(crate) fn clean_up(&self) {
        self.unregister_commands();
        self.unregister_permissions();
        self.unregister_worldgen_overlays();
        self.stop_areas();
        self.remove_breaking_rules();
        self.stop_containers();
        if let Some(voice_chat) = self.server.voice_chat.get() {
            voice_chat.forget_plugin(&self.metadata.name);
        }
    }

    fn unregister_commands(&self) {
        let source = self.metadata.name.clone();
        self.server.command_dispatcher.rcu(|dispatcher| {
            let mut new_dispatcher = (**dispatcher).clone();
            new_dispatcher.deactivate_commands_from_source(&source);
            Arc::new(new_dispatcher)
        });

        self.reload_commands_for_everyone();
    }

    /// Removes every permission node this plugin registered, so it is free again
    fn unregister_permissions(&self) {
        self.permission_manager
            .unregister_namespace(&self.metadata.name);
    }

    /// Lets the saved areas of this plugin take effect again.
    pub(crate) fn start_areas(&self) {
        for world in self.server.worlds.load().iter() {
            world.areas.start(&self.metadata.name);
        }
    }

    /// Takes the areas of this plugin away until it runs again.
    fn stop_areas(&self) {
        for world in self.server.worlds.load().iter() {
            world.areas.stop(&self.metadata.name);
        }
    }

    fn remove_breaking_rules(&self) {
        for world in self.server.worlds.load().iter() {
            world.breaking_rules.remove_all_of(&self.metadata.name);
        }
    }

    /// Declares a kind of container, or replaces one of this plugin.
    ///
    /// # Errors
    /// Another plugin has a kind with this name.
    pub fn register_container_kind(&self, kind: ContainerKind) -> Result<(), String> {
        self.server
            .container_kinds
            .register(&self.metadata.name, kind)
    }

    /// Takes a kind of container of this plugin back. Returns whether there was one.
    #[must_use]
    pub fn unregister_container_kind(&self, name: &str) -> bool {
        self.server
            .container_kinds
            .unregister(&self.metadata.name, |kind| kind == name)
    }

    /// Takes the containers of this plugin out of use until it runs again.
    fn stop_containers(&self) {
        self.server
            .container_kinds
            .unregister(&self.metadata.name, |_| true);
    }

    /// Removes the worldgen overlays this plugin added to any world.
    fn unregister_worldgen_overlays(&self) {
        use puffkin_world::generation::generator::WorldGenerator;

        let owner = self.metadata.name.as_str();
        for world in self.server.worlds.load().iter() {
            world.level.world_gen.rcu(|current| {
                let WorldGenerator::Hybrid(hybrid) = &**current else {
                    return Arc::clone(current);
                };
                hybrid
                    .without_overlays(|overlay| overlay.owner.as_deref() == Some(owner))
                    .map_or_else(
                        || Arc::clone(current),
                        |next| Arc::new(WorldGenerator::Hybrid(Box::new(next))),
                    )
            });
        }
    }

    /// Reloads (resends) all commands for all currently online players.
    pub fn reload_commands_for_everyone(&self) {
        for world in self.server.worlds.load().iter() {
            for player in world.players.load().iter() {
                self.reload_commands_for(player);
            }
        }
    }

    /// Reloads (resends) all commands for a particular player on the server.
    ///
    /// # Arguments
    /// - `player`: The player for which the commands will be reloaded.
    pub fn reload_commands_for(&self, player: &Arc<Player>) {
        let command_dispatcher = self.server.command_dispatcher.load();
        if let ClientPlatform::Bedrock(_) = player.client.as_ref() {
            client_suggestions::send_bedrock_commands_packet(
                player,
                &self.server,
                &command_dispatcher,
            );
        } else {
            client_suggestions::send_c_commands_packet(player, &self.server, &command_dispatcher);
        }
    }

    /// Register a permission for this plugin
    pub fn register_permission(&self, permission: Permission) -> Result<(), String> {
        // Ensure the permission has the correct namespace
        if !permission
            .node
            .starts_with(&format!("{}:", self.metadata.name))
        {
            return Err(format!(
                "Permission {} must use the plugin's namespace ({})",
                permission.node, self.metadata.name
            ));
        }

        // Held across the insert, so the last sweep comes after it
        let sealed = self.sealed.read().unwrap_or_else(PoisonError::into_inner);
        if *sealed {
            return Err(format!("Plugin {} is unloading", self.metadata.name));
        }
        self.permission_manager.register_permission(permission)
    }

    /// Check if a player has a permission
    #[must_use]
    pub fn player_has_permission(&self, player_uuid: &uuid::Uuid, permission: &str) -> bool {
        // If the player isn't online, we need to find their op level
        let player_op_level = self
            .server
            .get_player_by_uuid(*player_uuid)
            .map_or(PermissionLvl::Zero, |player| player.permission_lvl.load());

        self.permission_manager
            .has_permission(player_uuid, permission, player_op_level)
    }

    /// Runs `task` in the background, on a runtime of the plugin.
    ///
    /// The server does not wait for it, so it can take as long as it needs. Timers, sockets and
    /// `tokio::spawn` work in it.
    ///
    /// The handle yields `None` if the plugin was unloaded first. Tasks are stopped after
    /// `on_unload`, the next time they wait. Await the ones that must finish in there.
    ///
    /// What a task starts with `tokio::spawn` is not stopped. It goes on after the plugin was
    /// unloaded, so start it with `spawn_task` as well.
    pub fn spawn_task<F>(&self, task: F) -> JoinHandle<Option<F::Output>>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        self.tasks.spawn(task)
    }

    /// Registers an event handler that runs in the background, on a runtime of the plugin.
    ///
    /// The handler gets its own copy of the event, as the blocking handlers left it. That can
    /// be a cancelled one. Nobody waits for the handler, so it can take as long as it needs, and
    /// several events can be handled at the same time.
    ///
    /// Don't put `#[with_runtime]` on the handler, a runtime cannot start inside another one.
    pub fn register_event_background<E: Payload + Clone + 'static, H>(&self, handler: Arc<H>)
    where
        H: EventRoHandler<E> + 'static,
    {
        let handler: Arc<dyn DynEventHandler> = Arc::new(TypedEventBackgroundHandler {
            handler,
            tasks: self.tasks.clone(),
            source: self.metadata.name.clone(),
            _phantom: std::marker::PhantomData,
        });
        self.register_event_dyn(E::get_name_static(), &handler);
    }

    /// Registers an event handler for a specific event type.
    ///
    /// The handler may only read, not modify the event payload.
    /// All nonblocking handlers are ran concurrently, after the
    /// blocking ones are done. The server still waits for them, see
    /// [`tasks`](super::tasks).
    ///
    /// # Type Parameters
    /// - `E`: The event type that the handler will respond to.
    /// - `H`: The type of the event handler.
    ///
    /// # Arguments
    /// - `handler`: A reference to the event handler.
    /// - `priority`: The priority of the event handler.
    ///
    /// # Constraints
    /// The handler must implement the `EventRoHandler<E>` trait.
    pub fn register_event_nonblocking<E: Payload + 'static, H>(
        &self,
        handler: Arc<H>,
        priority: EventPriority,
    ) where
        H: EventRoHandler<E> + 'static,
    {
        let handler: Arc<dyn DynEventHandler> = Arc::new(TypedEventRoHandler {
            handler,
            priority,
            source: Some(self.metadata.name.clone()),
            _phantom: std::marker::PhantomData,
        });
        self.register_event_dyn(E::get_name_static(), &handler);
    }

    /// Registers an event handler for a specific event type.
    ///
    /// The handler is permitted to modify the event payload.
    /// Blocking handlers are run sequentially, before any
    /// non-blocking ones. The server waits for them, see
    /// [`tasks`](super::tasks).
    ///
    /// # Type Parameters
    /// - `E`: The event type that the handler will respond to.
    /// - `H`: The type of the event handler.
    ///
    /// # Arguments
    /// - `handler`: A reference to the event handler.
    /// - `priority`: The priority of the event handler.
    ///
    /// # Constraints
    /// The handler must implement the `EventRwHandler<E>` trait.
    pub fn register_event_blocking<E: Payload + 'static, H>(
        &self,
        handler: Arc<H>,
        priority: EventPriority,
    ) where
        H: EventRwHandler<E> + 'static,
    {
        let handler: Arc<dyn DynEventHandler> = Arc::new(TypedEventRwHandler {
            handler,
            priority,
            source: Some(self.metadata.name.clone()),
            _phantom: std::marker::PhantomData,
        });
        self.register_event_dyn(E::get_name_static(), &handler);
    }

    /// Registers an event handler for a specific event type.
    ///
    /// # Type Parameters
    /// - `H`: The type of the event handler.
    ///
    /// # Arguments
    /// - `handler`: A reference to the event handler.
    /// - `priority`: The priority of the event handler.
    ///
    /// # Constraints
    /// The handler must implement the `DynEventHandler` trait.
    pub fn register_event_dyn(&self, event_type: &'static str, handler: &Arc<dyn DynEventHandler>) {
        self.plugin_manager
            .register_dyn_if(event_type, handler, || !self.is_closed());
    }

    /// Registers the placeholder `%<plugin>_<name>%`.
    ///
    /// The handler sets the value in the [`PlaceholderRequest`] for each text with it. The name
    /// can be followed by an argument, and the last placeholder with a name replaces the others.
    ///
    /// # Errors
    /// The name can't be written between two `%`.
    pub fn register_placeholder<H: EventRwHandler<PlaceholderRequest> + 'static>(
        &self,
        name: &str,
        handler: Arc<H>,
    ) -> Result<(), String> {
        let handler = TypedEventRwHandler {
            handler,
            priority: EventPriority::Normal,
            source: Some(self.metadata.name.clone()),
            _phantom: std::marker::PhantomData,
        };
        self.register_placeholder_dyn(name, handler)
    }

    /// Like [`Self::register_placeholder`], for a handler of any kind.
    ///
    /// # Errors
    /// The name can't be written between two `%`.
    pub fn register_placeholder_dyn(
        &self,
        name: &str,
        handler: impl DynEventHandler + 'static,
    ) -> Result<(), String> {
        let handler = PlaceholderHandler::new(&self.metadata.name, name, handler)?;
        let handler: Arc<dyn DynEventHandler> = Arc::new(handler);
        self.register_event_dyn(PlaceholderRequest::get_name_static(), &handler);
        Ok(())
    }

    /// Lets a handler change how items look to a player, without changing the items.
    ///
    /// It adds to the [`ItemLookRequest::look`] of each kind of item that a player sees. The one
    /// with a higher priority comes first. Buttons in menus of plugins stay as they are, unless
    /// it `wants_buttons`.
    pub fn register_item_look<H: EventRwHandler<ItemLookRequest> + 'static>(
        &self,
        handler: Arc<H>,
        priority: EventPriority,
        wants_buttons: bool,
    ) {
        let handler = TypedEventRwHandler {
            handler,
            priority,
            source: Some(self.metadata.name.clone()),
            _phantom: std::marker::PhantomData,
        };
        self.register_item_look_dyn(handler, wants_buttons);
    }

    /// Like [`Self::register_item_look`], for a handler of any kind.
    pub fn register_item_look_dyn(
        &self,
        handler: impl DynEventHandler + 'static,
        wants_buttons: bool,
    ) {
        let handler: Arc<dyn DynEventHandler> =
            Arc::new(ItemLookHandler::new(handler, wants_buttons));
        self.register_event_dyn(ItemLookRequest::get_name_static(), &handler);
    }

    /// Registers a custom plugin loader that can load additional plugin types.
    ///
    /// This method allows plugins to extend the server with support for loading
    /// plugins in different formats (e.g., Lua, JavaScript, Python). When a new
    /// loader is registered, the plugin manager will automatically attempt to load
    /// any previously unloadable files in the plugins directory with this new loader.
    ///
    /// # Arguments
    /// - `loader`: The custom plugin loader implementation to register.
    ///
    /// # Returns
    /// What happened to the files waiting for a loader. From `on_load` that is
    /// [`LoaderRetry::Pending`](crate::plugin::LoaderRetry::Pending): they may depend on this
    /// plugin, so they load after this call returns.
    ///
    /// # Example
    ///
    /// ```ignore
    /// // Create and register a custom Lua plugin loader
    /// let lua_loader = Arc::new(LuaPluginLoader::new());
    /// context.register_plugin_loader(lua_loader).await;
    /// ```
    pub async fn register_plugin_loader(
        &self,
        loader: Arc<dyn crate::plugin::loader::PluginLoader>,
    ) -> crate::plugin::LoaderRetry {
        self.plugin_manager
            .add_owned_loader(&self.server, Some(self), loader)
            .await
    }

    /// Initializes logging via the tracing crate for the plugin.
    pub fn init_log(&self) {
        if let Some(Some((_logger_impl, level, config))) = self.logger.get() {
            let fmt_layer = fmt::layer()
                .with_writer(std::io::stderr)
                .with_ansi(config.color)
                .with_ansi_sanitization(false)
                .with_target(config.target)
                .with_thread_names(config.threads)
                .with_thread_ids(config.thread_ids);

            if config.timestamp {
                let fmt_layer = fmt_layer.with_timer(fmt::time::UtcTime::new(
                    time::macros::format_description!(
                        "[year]-[month]-[day] [hour]:[minute]:[second]"
                    ),
                ));
                let _ = tracing_subscriber::registry()
                    .with(*level)
                    .with(fmt_layer)
                    .try_init();
            } else {
                let fmt_layer = fmt_layer.without_time();
                let _ = tracing_subscriber::registry()
                    .with(*level)
                    .with(fmt_layer)
                    .try_init();
            }
        }
    }

    pub fn log(&self, message: impl std::fmt::Display) {
        let level = if let Some(Some((_, level, _))) = self.logger.get() {
            level.into_level().unwrap_or(Level::INFO)
        } else {
            Level::INFO
        };
        plugin_log!(level, &self.metadata.name, "{}", message);
    }
}
