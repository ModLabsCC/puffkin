//! Answers the layer's calls about the server, its players and its worlds. They come from any
//! plugin thread, so nothing here may wait for the tick.

use std::{
    collections::HashSet,
    net::SocketAddr,
    sync::{
        Arc, Mutex, PoisonError, RwLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

use puffkin_core::build_info::version;
use puffkin_core::{
    entity::{Entity, EntityBase, player::Player},
    plugin::player::player_teleport::TeleportCause,
    server::Server,
    world::World,
};
use puffkin_data::dimension::Dimension;
use puffkin_util::{math::vector2::Vector2, permission::PermissionLvl, text::TextComponent};
use soulshale_abi::{
    Location, Str, Uuid, Vec3, WorldHandle,
    players::{PlayerPosition, position_flag},
    server::{AccessEntry, ServerStats, ServerVersion, tick_flag},
    status,
    worlds::environment,
};
use soulshale_plugin_host::{
    Handover, Location as Place, ServerHost, Text, WorldTask,
    api::{self, Caller, Error, Result},
};

use crate::{
    bridge::BRAND, client::Views, convert, drafts::Drafts, inventories::Containers, items::Stacks,
    main_thread, packets::Packets, world::WorldView,
};

pub struct GameServer {
    pub server: Arc<Server>,
    pub packets: Arc<Packets>,
    /// Every world there was, at its index. An index is never used again, so a handle a plugin
    /// kept can't mean another world.
    worlds: RwLock<Vec<uuid::Uuid>>,
    tasks: Mutex<Vec<(u32, WorldTask)>>,
    tick: AtomicU64,
    pub stacks: Stacks,
    pub containers: Containers,
    /// Entities an event is about that are not in their world yet.
    arriving: Mutex<Vec<Arc<dyn EntityBase>>>,
    /// Players an event is about that are not in their world any more.
    leaving: Mutex<Vec<Arc<Player>>>,
    /// Whether a plugin is closing a menu, not its player.
    pub closing: AtomicBool,
    pub views: Views,
    pub drafts: Drafts,
    /// Whether the players have to get the recipes again.
    pub recipes_changed: AtomicBool,
    /// The chunks plugins keep loaded, by world index.
    pub chunk_tickets: Mutex<HashSet<(u32, Vector2<i32>)>>,
}

/// Ends [`GameServer::arriving`] or [`GameServer::leaving`]. Events nest, so the last one ends
/// first.
pub struct Kept<'a, T>(&'a Mutex<Vec<T>>);

impl<'a, T> Kept<'a, T> {
    fn new(list: &'a Mutex<Vec<T>>, value: T) -> Self {
        list.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(value);
        Self(list)
    }
}

impl<T> Drop for Kept<'_, T> {
    fn drop(&mut self) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).pop();
    }
}

impl GameServer {
    pub fn new(server: Arc<Server>, packets: Arc<Packets>) -> Self {
        Self {
            server,
            packets,
            worlds: RwLock::new(Vec::new()),
            tasks: Mutex::new(Vec::new()),
            tick: AtomicU64::new(0),
            stacks: Stacks::default(),
            containers: Containers::default(),
            arriving: Mutex::default(),
            leaving: Mutex::default(),
            closing: AtomicBool::new(false),
            views: Views::default(),
            drafts: Drafts::default(),
            recipes_changed: AtomicBool::new(false),
            chunk_tickets: Mutex::default(),
        }
    }

    /// Lets plugins use `entity` before it is in its world, until the result is dropped.
    pub fn arriving(&self, entity: Arc<dyn EntityBase>) -> Kept<'_, Arc<dyn EntityBase>> {
        Kept::new(&self.arriving, entity)
    }

    /// Lets plugins use `player` after it left its world, until the result is dropped.
    pub fn leaving(&self, player: Arc<Player>) -> Kept<'_, Arc<Player>> {
        // Hiding a player ends when it quits
        for viewer in self.server.get_all_players() {
            viewer.mark_entity_hidden(player.gameprofile.id, false);
        }
        Kept::new(&self.leaving, player)
    }

    /// An online player, or one that is just leaving.
    pub fn find_player(&self, id: uuid::Uuid) -> Option<Arc<Player>> {
        self.server.get_player_by_uuid(id).or_else(|| {
            self.leaving
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .iter()
                .find(|player| player.gameprofile.id == id)
                .cloned()
        })
    }

    /// An entity of `world` that is on its way there.
    pub fn find_arriving(&self, world: &World, id: uuid::Uuid) -> Option<Arc<dyn EntityBase>> {
        self.arriving
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .map(|entity| (entity, entity.get_entity()))
            .find(|(_, base)| base.entity_uuid == id && base.world.load().uuid == world.uuid)
            .map(|(entity, _)| entity.clone())
    }

    pub fn handle(&self, world: &World) -> WorldHandle {
        let find = |worlds: &[uuid::Uuid]| worlds.iter().position(|id| *id == world.uuid);
        let known = find(&self.worlds.read().unwrap_or_else(PoisonError::into_inner));
        let index = known.unwrap_or_else(|| {
            let mut worlds = self.worlds.write().unwrap_or_else(PoisonError::into_inner);
            find(&worlds).unwrap_or_else(|| {
                worlds.push(world.uuid);
                worlds.len() - 1
            })
        });
        handle_at(convert::count(index))
    }

    pub fn world(&self, handle: WorldHandle) -> Result<Arc<World>> {
        self.world_at(handle.index)
            .ok_or_else(|| Error::not_found("the world is not loaded"))
    }

    fn world_at(&self, index: u32) -> Option<Arc<World>> {
        let id = *self
            .worlds
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .get(index as usize)?;
        let worlds = self.server.worlds.load();
        worlds.iter().find(|world| world.uuid == id).cloned()
    }

    pub fn view(self: &Arc<Self>, index: u32) -> Option<WorldView> {
        let world = self.world_at(index)?;
        Some(WorldView::new(self.clone(), world, handle_at(index)))
    }

    pub fn view_of(self: &Arc<Self>, world: &Arc<World>) -> WorldView {
        WorldView::new(self.clone(), world.clone(), self.handle(world))
    }

    pub fn views(self: &Arc<Self>) -> Vec<WorldView> {
        let worlds = self.server.worlds.load();
        worlds.iter().map(|world| self.view_of(world)).collect()
    }

    pub fn player(&self, player: Uuid) -> Result<Arc<Player>> {
        self.find_player(convert::uuid(player))
            .ok_or_else(|| Error::not_found("the player is not online"))
    }

    /// The world an entity or player is in.
    pub fn entity_world(&self, entity: u128) -> Option<u32> {
        let id = uuid::Uuid::from_u128(entity);
        if let Some(player) = self.find_player(id) {
            return Some(self.handle(&player.world()).index);
        }
        let worlds = self.server.worlds.load();
        let world = worlds.iter().find(|world| {
            world.get_entity_by_uuid(id).is_some() || self.find_arriving(world, id).is_some()
        })?;
        Some(self.handle(world).index)
    }

    pub fn take_world_tasks(&self) -> Vec<(u32, WorldTask)> {
        std::mem::take(&mut *self.tasks.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Counts a tick of the plugins. The server's own ticks go on while they start, so with
    /// those a delay set in `onEnable` would be over at once.
    pub fn next_tick(&self) -> u64 {
        self.tick.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// Moves a player, also to another world, before it returns.
    pub fn move_player_now(&self, player: &Arc<Player>, to: &Location) -> Result<()> {
        let world = self.world(to.world)?;
        let position = convert::vector(to.pos);
        let (yaw, pitch) = (Some(to.yaw), Some(to.pitch));
        if Arc::ptr_eq(&player.world(), &world) {
            player.teleport_with_cause(position, yaw, pitch, world, TeleportCause::Plugin);
            return Ok(());
        }
        let moving =
            player.teleport_world_with_cause(world, position, yaw, pitch, TeleportCause::Plugin);
        if main_thread::wait(moving) {
            Ok(())
        } else {
            Err(Error::new(status::DENIED, "the teleport was cancelled"))
        }
    }

    /// Moves a player soon, also to another world.
    pub fn move_player(&self, player: &Arc<Player>, to: &Location) -> Result<()> {
        let world = self.world(to.world)?;
        let position = convert::vector(to.pos);
        let (yaw, pitch) = (Some(to.yaw), Some(to.pitch));
        if Arc::ptr_eq(&player.world(), &world) {
            player.teleport_with_cause(position, yaw, pitch, world, TeleportCause::Plugin);
        } else {
            let player = player.clone();
            self.server.runtime.spawn(async move {
                player
                    .teleport_world_with_cause(world, position, yaw, pitch, TeleportCause::Plugin)
                    .await;
            });
        }
        Ok(())
    }

    /// [`Self::move_player`] to where an event of the host says.
    pub fn send_to(&self, player: &Arc<Player>, to: &Place) -> Result<()> {
        let [x, y, z] = to.pos;
        self.move_player(
            player,
            &Location {
                world: handle_at(to.world),
                pos: Vec3 { x, y, z },
                yaw: to.yaw,
                pitch: to.pitch,
            },
        )
    }

    /// Whether the world is an added one: the server's own dimensions share a folder.
    pub fn is_extra(&self, world: &World) -> bool {
        let worlds = self.server.worlds.load();
        let root = |world: &World| world.level.level_folder.root_folder.clone();
        worlds.first().is_some_and(|main| root(main) != root(world))
    }

    /// The key plugins know the world by. An added world has its folder's name, as
    /// `WorldCreator` gives it.
    pub fn dimension(&self, world: &World) -> String {
        if self.is_extra(world) {
            format!("minecraft:{}", world.get_world_name().to_lowercase())
        } else {
            world.dimension.minecraft_name.to_owned()
        }
    }

    pub fn position_of(&self, player: &Player) -> PlayerPosition {
        let (yaw, pitch) = player.rotation();
        let mut flags = 0;
        if player.living_entity.is_alive() {
            flags |= position_flag::ALIVE;
        }
        if player.is_spectator() {
            flags |= position_flag::SPECTATOR;
        }
        PlayerPosition {
            size: convert::size_of::<PlayerPosition>(),
            player: convert::abi_uuid(player.gameprofile.id),
            world: self.handle(&player.world()),
            pos: convert::abi_vec(player.position()),
            eye: convert::abi_vec(player.eye_position()),
            yaw,
            pitch,
            flags,
        }
    }
}

const fn handle_at(index: u32) -> WorldHandle {
    WorldHandle {
        index,
        generation: 1,
    }
}

pub const fn environment(dimension: &Dimension) -> u32 {
    match dimension.minecraft_name.as_bytes() {
        b"minecraft:overworld" => environment::NORMAL,
        b"minecraft:the_nether" => environment::NETHER,
        b"minecraft:the_end" => environment::THE_END,
        _ => environment::CUSTOM,
    }
}

impl api::WorldHandles for GameServer {
    fn current_handle(&self, index: u32) -> Option<WorldHandle> {
        self.world_at(index).map(|_| handle_at(index))
    }
}

impl api::ServerGlobal for GameServer {
    fn stats(&self, _: &Caller<'_>) -> Result<ServerStats> {
        Ok(ServerStats {
            size: convert::size_of::<ServerStats>(),
            tick: self.tick.load(Ordering::Relaxed),
            mspt: self.server.get_mspt(),
            tps: self.server.get_tps(),
            tick_rate: f64::from(self.server.tick_rate_manager.tickrate()),
            online: convert::count(self.server.get_player_count()),
            max_players: self.server.max_players(),
        })
    }

    fn version(&self, _: &Caller<'_>, out: &mut dyn FnMut(&ServerVersion)) -> Result<()> {
        use puffkin_data::packet::CURRENT_MC_VERSION;
        let game = CURRENT_MC_VERSION.to_string();
        out(&ServerVersion {
            size: convert::size_of::<ServerVersion>(),
            protocol: CURRENT_MC_VERSION.protocol_version(),
            game: Str::new(&game),
            software: Str::new(BRAND),
            software_version: Str::new(version()),
        });
        Ok(())
    }

    fn broadcast(&self, _: &Caller<'_>, message: Text<'_>) -> Result<()> {
        let message = convert::text(message);
        for player in self.server.get_all_players() {
            player.send_system_message(&message);
        }
        tracing::info!("{}", message.to_pretty_console());
        Ok(())
    }

    fn motd(&self, _: &Caller<'_>) -> Result<String> {
        Ok(convert::json(&TextComponent::from_mini_message(
            &self.server.advanced_config.networking.java.motd,
        )))
    }

    fn respawn_world(&self, _: &Caller<'_>) -> Result<WorldHandle> {
        Ok(self.handle(&self.server.find_respawn_dimension()))
    }

    fn tick_state(&self, _: &Caller<'_>) -> Result<u32> {
        let ticks = &self.server.tick_rate_manager;
        let mut state = 0;
        if ticks.is_frozen() {
            state |= tick_flag::FROZEN;
        }
        if ticks.is_sprinting() {
            state |= tick_flag::SPRINTING;
        }
        if ticks.is_stepping_forward() {
            state |= tick_flag::STEPPING;
        }
        if self.server.advanced_config.networking.proxy.enabled {
            state |= tick_flag::PROXY_ENABLED;
        }
        Ok(state)
    }

    fn tick_times(&self, _: &Caller<'_>, out: &mut dyn FnMut(&i64)) -> Result<()> {
        self.server.get_tick_times_nanos_copy().iter().for_each(out);
        Ok(())
    }

    fn spawn_protection(&self, _: &Caller<'_>) -> Result<i32> {
        Ok(i32::try_from(self.server.basic_config.spawn_protection).unwrap_or(i32::MAX))
    }

    fn idle_timeout(&self, _: &Caller<'_>) -> Result<i32> {
        Ok(self.server.player_idle_timeout.load(Ordering::Relaxed))
    }

    fn default_game_mode(&self, _: &Caller<'_>) -> Result<i32> {
        let mode = self
            .server
            .defaultgamemode
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .gamemode;
        Ok(mode as i32)
    }

    fn next_entity_id(&self, _: &Caller<'_>) -> Result<i32> {
        Ok(puffkin_core::entity::Entity::reserve_ids(1))
    }

    fn access_set(&self, _: &Caller<'_>, entry: &AccessEntry, add: bool) -> Result<()> {
        self.change_access(entry, add)
    }

    fn access_get(&self, _: &Caller<'_>, list: u32, player: Uuid, name: &str) -> Result<bool> {
        self.has_access(list, player, name)
    }

    fn access_list(&self, _: &Caller<'_>, list: u32, out: &mut dyn FnMut(&Uuid)) -> Result<()> {
        self.list_access(list, out)
    }

    fn ban_entries(&self, _: &Caller<'_>, list: u32, out: &mut dyn FnMut(&Str)) -> Result<()> {
        for entry in self.ban_list(list)? {
            out(&Str::new(&entry));
        }
        Ok(())
    }

    fn save_players(&self, _: &Caller<'_>) -> Result<()> {
        self.server
            .player_data_storage
            .save_all_players(&self.server)
            .map_err(|e| Error::new(status::ERROR, e.to_string()))
    }
}

impl api::BedrockGlobal for GameServer {}
impl api::HostingGlobal for GameServer {
    fn reserve_entity_ids(&self, _: &Caller<'_>, count: u32) -> Result<i32> {
        i32::try_from(count)
            .map(Entity::reserve_ids)
            .map_err(|_| Error::invalid("too many ids"))
    }
}
impl api::MapsGlobal for GameServer {}
impl api::MenuStorageGlobal for GameServer {}
impl api::SchedulerGlobal for GameServer {}
impl api::StructuresGlobal for GameServer {}
impl api::TrimGlobal for GameServer {}

impl ServerHost for GameServer {
    fn spawn_background(&self, job: Box<dyn FnOnce() + Send>) {
        self.server.runtime.spawn_blocking(job);
    }

    fn shutdown(&self, reason: &str) {
        tracing::info!("A plugin stops the server: {reason}");
        self.server.stop();
    }

    fn run_on_world(&self, world: u32, task: WorldTask) -> bool {
        let known = self.world_at(world).is_some();
        if known {
            self.tasks
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push((world, task));
        }
        known
    }

    fn plugin_disabled(&self, plugin: &str) {
        tracing::warn!("The plugin {plugin} was disabled");
    }

    fn is_operator(&self, player: u128) -> bool {
        self.find_player(uuid::Uuid::from_u128(player))
            .is_some_and(|player| player.permission_lvl.load() > PermissionLvl::Zero)
    }

    fn player_world(&self, player: u128) -> Option<u32> {
        let player = self.find_player(uuid::Uuid::from_u128(player))?;
        Some(self.handle(&player.world()).index)
    }

    fn handover(&self) -> Option<&dyn Handover> {
        None
    }
}

/// The address plugins see of a client that logs in.
pub fn login_address(address: &SocketAddr) -> String {
    address.ip().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugins_know_the_vanilla_dimensions() {
        let environments = [
            Dimension::OVERWORLD,
            Dimension::THE_NETHER,
            Dimension::THE_END,
            Dimension::OVERWORLD_CAVES,
        ]
        .map(|dimension| environment(&dimension));
        assert_eq!(
            environments,
            [
                environment::NORMAL,
                environment::NETHER,
                environment::THE_END,
                environment::CUSTOM
            ]
        );
    }
}
