use std::{
    collections::HashSet,
    fmt::Debug,
    future::Future,
    sync::{Arc, Weak},
};

use tokio_util::sync::CancellationToken;
use wasmtime::component::{Resource, ResourceTable};
use wasmtime_wasi::{WasiCtx, WasiCtxBuilder, WasiCtxView, WasiView};
use wasmtime_wasi_http::{
    RequestOptions, WasiBody, WasiHttpCtx, WasiHttpCtxView, WasiHttpHooks, WasiHttpView,
};

use crate::plugin::WasmPlugin;
use crate::services::ServiceAddresses;
use puffkin_core::{entity::player::Player, plugin::PluginManager, server::Server, world::World};
use puffkin_util::math::vector2::Vector2;
use puffkin_world::chunk::ChunkData;

/// A chunk that a plugin holds. It can unload at any moment, also between two calls of the plugin,
/// so nothing but its place is certain.
#[derive(Clone)]
pub struct PluginChunk {
    pub world: Arc<World>,
    pub pos: Vector2<i32>,
    data: Weak<ChunkData>,
}

impl PluginChunk {
    #[must_use]
    pub fn new(world: Arc<World>, chunk: &Arc<ChunkData>) -> Self {
        let pos = Vector2::new(chunk.x, chunk.z);
        let data = Arc::downgrade(chunk);
        Self { world, pos, data }
    }

    /// What is in the chunk, also if it unloaded and somebody has loaded it again.
    #[must_use]
    pub fn loaded(&self) -> Option<Arc<ChunkData>> {
        let loaded = &self.world.level.loaded_chunks;
        let now = loaded.get(&self.pos).map(|chunk| chunk.value().clone());
        now.or_else(|| self.data.upgrade())
    }
}

pub struct WasmCommand {
    pub names: Vec<String>,
    pub builder: puffkin_core::command::argument_builder::CommandArgumentBuilder,
}

impl WasmCommand {
    #[must_use]
    pub fn new(names: Vec<String>, description: String) -> Self {
        let primary = names.first().cloned().unwrap_or_default();
        let builder = puffkin_core::command::argument_builder::command(primary, description);
        Self { names, builder }
    }

    #[must_use]
    pub fn then(mut self, child: WasmCommandNode) -> Self {
        use puffkin_core::command::argument_builder::ArgumentBuilder;
        self.builder = self.builder.then(child.into_detached_node());
        self
    }

    #[must_use]
    pub fn executes(
        mut self,
        executor: impl puffkin_core::command::node::CommandExecutor + 'static,
    ) -> Self {
        use puffkin_core::command::argument_builder::ArgumentBuilder;
        self.builder = self.builder.executes(executor);
        self
    }
}

pub enum WasmCommandNode {
    Literal(puffkin_core::command::argument_builder::LiteralArgumentBuilder),
    Argument(puffkin_core::command::argument_builder::RequiredArgumentBuilder),
}

impl WasmCommandNode {
    #[must_use]
    pub fn then(self, child: Self) -> Self {
        use puffkin_core::command::argument_builder::ArgumentBuilder;
        match self {
            Self::Literal(b) => Self::Literal(b.then(child.into_detached_node())),
            Self::Argument(b) => Self::Argument(b.then(child.into_detached_node())),
        }
    }

    #[must_use]
    pub fn executes(
        self,
        executor: impl puffkin_core::command::node::CommandExecutor + 'static,
    ) -> Self {
        use puffkin_core::command::argument_builder::ArgumentBuilder;
        match self {
            Self::Literal(b) => Self::Literal(b.executes(executor)),
            Self::Argument(b) => Self::Argument(b.executes(executor)),
        }
    }

    #[must_use]
    pub fn suggests(
        self,
        provider: impl puffkin_core::command::suggestion::provider::SuggestionProvider + 'static,
    ) -> Self {
        match self {
            Self::Literal(b) => Self::Literal(b),
            Self::Argument(b) => Self::Argument(b.suggests(provider)),
        }
    }

    #[must_use]
    pub fn requires(self, permission: String) -> Self {
        use puffkin_core::command::argument_builder::ArgumentBuilder;
        match self {
            Self::Literal(b) => Self::Literal(b.requires(permission)),
            Self::Argument(b) => Self::Argument(b.requires(permission)),
        }
    }

    #[must_use]
    pub fn into_detached_node(self) -> puffkin_core::command::node::detached::DetachedNode {
        use puffkin_core::command::argument_builder::ArgumentBuilder;
        match self {
            Self::Literal(b) => {
                puffkin_core::command::node::detached::DetachedNode::Literal(b.build())
            }
            Self::Argument(b) => {
                puffkin_core::command::node::detached::DetachedNode::Argument(b.build())
            }
        }
    }
}

#[derive(Clone)]
pub enum ScoreboardProvider {
    World(Arc<World>),
    Player(Arc<Player>),
}

#[derive(Clone)]
pub enum InventoryProvider {
    Generic(Arc<dyn puffkin_inventory::Inventory>),
    PlayerMain(Arc<Player>),
    PlayerEnderChest(Arc<Player>),
}

#[derive(Clone)]
pub struct ContainerBlockEntity {
    pub provider: Arc<dyn puffkin_core::block::entities::BlockEntity>,
    pub inventory: Arc<dyn puffkin_inventory::Inventory>,
}

#[derive(Clone)]
pub struct ChunkBuffer {
    pub x: i32,
    pub z: i32,
    pub min_y: i32,
    pub height: u32,
    pub proto_chunk: Arc<std::sync::Mutex<puffkin_world::ProtoChunk>>,
}

pub struct PluginHostState {
    pub wasi_ctx: WasiCtx,
    pub wasi_http_ctx: WasiHttpCtx,
    pub wasi_http_hooks: PluginHttpHooks,
    pub resource_table: ResourceTable,
    pub limits: wasmtime::StoreLimits,
    pub plugin: Option<Weak<WasmPlugin>>,
    pub server: Option<Arc<Server>>,
    pub permissions: Vec<String>,
    pub name: Option<String>,
    /// Host filesystem data folder path for native WIT plugins (which do not run inside a WASI preopen).
    pub native_data_folder: Option<String>,
    /// What only players see because of this plugin.
    pub views: crate::views::Views,
    /// Where the runtime caches compiled Wasm, for modules the plugin hands to the server.
    pub cache_dir: Option<std::path::PathBuf>,
    /// Cancelled when the plugin starts to unload, so that it does not wait for others any more.
    pub unloading: CancellationToken,
    /// Kinds of packets that the plugin has sent and the server can't write.
    pub lost_packets: HashSet<String>,
}

impl Default for PluginHostState {
    fn default() -> Self {
        Self::new()
    }
}

impl PluginHostState {
    #[must_use]
    pub fn new() -> Self {
        let resource_table = ResourceTable::new();
        Self {
            wasi_ctx: WasiCtxBuilder::new()
                .inherit_stdout() // allow messages & errors to be printed
                .inherit_stderr() // before `on_load`, e.g. during metadata retrieval
                .build(),
            wasi_http_ctx: WasiHttpCtx::new(),
            wasi_http_hooks: PluginHttpHooks::default(),
            resource_table,
            limits: wasmtime::StoreLimitsBuilder::new().build(),
            plugin: None,
            server: None,
            permissions: Vec::new(),
            name: None,
            native_data_folder: None,
            views: crate::views::Views::default(),
            cache_dir: None,
            lost_packets: HashSet::new(),
            unloading: CancellationToken::new(),
        }
    }

    /// Says once for each kind that the plugin has sent a packet that can't be written.
    pub(crate) fn warn_about_lost_packet(&mut self, packet: &impl Debug) {
        let packet = format!("{packet:?}");
        // `ClientboundPacket::CLogin(CLogin { .. })`
        let variant = packet.split('(').next().unwrap_or_default();
        let kind = variant.rsplit("::").next().unwrap_or_default();
        if self.lost_packets.insert(kind.to_owned()) {
            let name = self.name.as_deref().unwrap_or("unknown");
            tracing::warn!(
                "Plugin {name} sent a {kind} that the server can't write, so it got lost. \
                 send_raw_packet takes all packets"
            );
        }
    }

    /// Runs server work that fires events, for a call that the plugin does not await.
    ///
    /// The plugin stands still during such a call, so a handler of it could only run afterwards.
    /// If a plugin `listens` to one of the events, the call does not wait for the work.
    pub(crate) fn run_firing(
        &self,
        listens: impl FnOnce(&PluginManager) -> bool,
        operation: impl FnOnce() + Send + 'static,
    ) -> wasmtime::Result<()> {
        if let Some(plugin) = self.plugin.as_ref().and_then(Weak::upgrade)
            && let Some(server) = &self.server
            && (listens(&server.plugin_manager) || plugin.store.has_unawaited_work())
        {
            return plugin.store.run_unawaited(operation);
        }
        operation();
        Ok(())
    }

    /// get a **borrowed** (or **owned**) [`Resource`]'s value from the resource table
    pub fn get<T: FromResource>(&self, res: &Resource<T>) -> wasmtime::Result<&T::Internal> {
        Ok(self.resource_table.get(&Resource::new_borrow(res.rep()))?)
    }

    pub fn get_mut<T: FromResource>(
        &mut self,
        res: &Resource<T>,
    ) -> wasmtime::Result<&mut T::Internal> {
        Ok(self
            .resource_table
            .get_mut(&Resource::new_borrow(res.rep()))?)
    }

    /// always returns an owned [`Resource`]
    pub fn add<T: FromResource>(&mut self, item: T::Internal) -> wasmtime::Result<Resource<T>> {
        Ok(Resource::new_own(self.resource_table.push(item)?.rep()))
    }

    /// take the value of an **owned** [`Resource`] from the resource table
    #[expect(
        clippy::needless_pass_by_value,
        reason = "Our 'cloning' then deletion of the handle wouldn't be sound if it still exists"
    )]
    pub fn take<T: FromResource>(&mut self, res: Resource<T>) -> wasmtime::Result<T::Internal> {
        debug_assert!(res.owned());
        Ok(self.resource_table.delete(Resource::new_own(res.rep()))?)
    }

    pub fn take_all<T: FromResource>(
        &mut self,
        list: Vec<Resource<T>>,
    ) -> wasmtime::Result<Vec<T::Internal>> {
        list.into_iter().map(|res| self.take(res)).collect()
    }

    /// requires an **owned** [`Resource`]
    pub fn drop<T: FromResource>(&mut self, res: Resource<T>) -> wasmtime::Result<()> {
        self.take(res)?;
        Ok(())
    }

    pub fn discard<T: FromResource>(&mut self, res: Resource<T>) {
        let _ = self.drop(res);
    }

    pub fn discard_to_be_removed<T: FromResource>(&mut self, res: &Resource<T>) {
        assert!(res.owned());
        let _ = self
            .resource_table
            .delete::<T::Internal>(Resource::new_own(res.rep()));
    }
}

/// The value behind each resource. `with: {}` definitions in `bindgen!` can't name these types,
/// because the macro runs in `puffkin-plugin-bindings`, which doesn't depend on the server.
pub trait FromResource: Sized + 'static
where
    Resource<Self>: Send + Sync + 'static,
{
    type Internal: Send + Sync + 'static;
}

#[derive(Default)]
pub struct PluginHttpHooks {
    pub allow_outbound: bool,
    pub services: ServiceAddresses,
}

impl WasiHttpHooks for PluginHttpHooks {
    fn send_request(
        &mut self,
        mut request: hyper::Request<WasiBody>,
        options: Option<RequestOptions>,
        fut: Box<dyn Future<Output = wasmtime_wasi_http::Result<()>> + Send>,
    ) -> Box<
        dyn Future<
                Output = wasmtime_wasi_http::Result<(
                    hyper::Response<WasiBody>,
                    Box<dyn Future<Output = wasmtime_wasi_http::Result<()>> + Send>,
                )>,
            > + Send,
    > {
        if !self.allow_outbound {
            return Box::new(async { Err(wasmtime_wasi_http::Error::HttpRequestDenied) });
        }

        let services = self.services.clone();
        Box::new(async move {
            services.check_request(&mut request).await?;
            let sent = wasmtime_wasi_http::default_hooks().send_request(request, options, fut);
            Box::into_pin(sent).await
        })
    }
}

impl WasiView for PluginHostState {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.wasi_ctx,
            table: &mut self.resource_table,
        }
    }
}

impl WasiHttpView for PluginHostState {
    fn http(&mut self) -> WasiHttpCtxView<'_> {
        WasiHttpCtxView {
            ctx: &mut self.wasi_http_ctx,
            table: &mut self.resource_table,
            hooks: &mut self.wasi_http_hooks,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generated_packets::java_clientbound_samples;

    #[test]
    fn names_each_kind_of_lost_packets_once() {
        let mut state = PluginHostState::new();
        for packet in java_clientbound_samples().iter().take(2) {
            state.warn_about_lost_packet(packet);
            state.warn_about_lost_packet(packet);
        }
        let expected = ["CAcknowledgeBlockChange", "CActionBar"];
        assert_eq!(
            state.lost_packets,
            HashSet::from(expected.map(str::to_owned))
        );
    }
}
