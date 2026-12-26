//! Lets players with the [Axiom](https://axiom.moulberry.com) mod edit worlds.
//!
//! A native version of Moulberry's `AxiomPaperPlugin`, which is under the MIT license, see
//! `LICENSE-AXIOM`. It speaks the same protocol, and the ones of older versions, see [`Protocol`].

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

mod annotations;
mod block_entity;
mod blueprint;
mod blueprints;
mod budget;
mod chunk_loads;
mod context;
mod edit;
mod entities;
mod entity_data;
mod heightmaps;
mod hotbars;
mod markers;
mod permission;
mod place;
mod player;
mod properties;
mod protocol;
mod queue;
mod request;
mod rules;
mod session;
mod tick_blocks;
mod tunnel;
mod wire;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError, atomic::AtomicU32, atomic::Ordering};

use puffkin_config::AxiomConfig;
use puffkin_core::{
    entity::player::Player,
    plugin::{
        BoxFuture, EventPriority, EventRwHandler,
        player::{
            player_changed_world::PlayerChangedWorldEvent,
            player_custom_payload::PlayerCustomPayloadEvent, player_join::PlayerJoinEvent,
            player_leave::PlayerLeaveEvent,
        },
        server::server_tick_start::ServerTickStartEvent,
    },
    server::Server,
    world::World,
};
use puffkin_protocol::java::client::play::CCustomPayload;
use rustc_hash::FxHashMap;
use uuid::Uuid;

use crate::{
    context::{Context, OLDER_CHANNELS},
    permission::Permission,
    queue::WorldState,
    rules::Rules,
    session::Session,
};

/// The channel on which both sides tell what they listen to.
const REGISTER: &str = "minecraft:register";

/// Ticks between two checks of who can use Axiom.
const CHECK_INTERVAL: u32 = 20;

/// Everything the server knows about players who use Axiom.
pub(crate) struct Axiom {
    config: AxiomConfig,
    rules: Rules,
    /// Channels clients may send on. Large packets come in parts on the first one.
    channels: Vec<&'static str>,
    /// Of everyone who is online, from the join event to the leave event.
    sessions: Mutex<FxHashMap<Uuid, Session>>,
    worlds: Mutex<FxHashMap<Uuid, WorldState>>,
    ticks: AtomicU32,
    blueprints_changed: blueprints::Changed,
    /// Of everyone who saved some, until the server stops.
    saved: Mutex<FxHashMap<Uuid, hotbars::Saved>>,
}

/// Lets players use Axiom on this server.
pub fn register(server: &Arc<Server>) {
    let config = server.advanced_config.axiom.clone();
    Permission::register_all(&server.permission_manager);
    session::register_limits(server, &config);
    let axiom = Arc::new(Axiom {
        rules: Rules::new(&config),
        channels: context::channels(&config),
        config,
        sessions: Mutex::default(),
        worlds: Mutex::default(),
        ticks: AtomicU32::new(0),
        blueprints_changed: blueprints::Changed::default(),
        saved: Mutex::default(),
    });
    let events = &server.plugin_manager;
    let priority = EventPriority::Normal;
    events.register_blocking::<PlayerJoinEvent, _>(axiom.clone(), priority.clone(), None);
    events.register_blocking::<PlayerLeaveEvent, _>(axiom.clone(), priority.clone(), None);
    events.register_blocking::<PlayerChangedWorldEvent, _>(axiom.clone(), priority.clone(), None);
    events.register_blocking::<PlayerCustomPayloadEvent, _>(axiom.clone(), priority.clone(), None);
    events.register_blocking::<ServerTickStartEvent, _>(axiom, priority, None);
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Axiom {
    const fn context<'a>(
        &'a self,
        server: &'a Arc<Server>,
        player: &'a Arc<Player>,
    ) -> Context<'a> {
        Context {
            axiom: self,
            server,
            player,
        }
    }

    /// Runs `change` on the session of a player who uses Axiom. `None` for everyone else.
    fn with_session<T>(
        &self,
        player: &Player,
        change: impl FnOnce(&mut Session) -> T,
    ) -> Option<T> {
        lock(&self.sessions)
            .get_mut(&player.gameprofile.id)
            .map(change)
    }

    /// Runs `change` on what is going on in a world.
    fn with_world<T>(&self, world: &World, change: impl FnOnce(&mut WorldState) -> T) -> T {
        change(lock(&self.worlds).entry(world.uuid).or_default())
    }

    fn tick(&self, server: &Arc<Server>) {
        let tick = self.ticks.fetch_add(1, Ordering::Relaxed);
        for player in server.get_all_players() {
            // Not everyone in the same tick
            let check = tick.wrapping_add(player.entity_id() as u32);
            self.context(server, &player)
                .tick(check.is_multiple_of(CHECK_INTERVAL));
        }
        blueprints::tick(self, server);
        let worlds = server.worlds.load();
        lock(&self.worlds).retain(|id, _| worlds.iter().any(|world| world.uuid == *id));
        for world in worlds.iter() {
            queue::tick(self, world);
            markers::tick(self, server, world);
            if tick.is_multiple_of(CHECK_INTERVAL) {
                properties::sync(self, server, world);
            }
        }
    }
}

impl EventRwHandler<PlayerJoinEvent> for Axiom {
    fn handle<'a>(
        &'a self,
        _: &'a Arc<Server>,
        event: &'a mut PlayerJoinEvent,
    ) -> BoxFuture<'a, ()> {
        // Mod loaders only send on channels the server listens to.
        let channels = [&self.channels, OLDER_CHANNELS].concat();
        event.player.try_send_client_packet(&CCustomPayload::new(
            REGISTER,
            channels.join("\0").as_bytes(),
        ));
        lock(&self.sessions)
            .entry(event.player.gameprofile.id)
            .or_default()
            .join();
        Box::pin(async {})
    }
}

impl EventRwHandler<PlayerLeaveEvent> for Axiom {
    fn handle<'a>(
        &'a self,
        _: &'a Arc<Server>,
        event: &'a mut PlayerLeaveEvent,
    ) -> BoxFuture<'a, ()> {
        lock(&self.sessions).remove(&event.player.gameprofile.id);
        Box::pin(async {})
    }
}

impl EventRwHandler<PlayerChangedWorldEvent> for Axiom {
    fn handle<'a>(
        &'a self,
        server: &'a Arc<Server>,
        event: &'a mut PlayerChangedWorldEvent,
    ) -> BoxFuture<'a, ()> {
        let context = self.context(server, &event.player);
        if context.is_active() {
            context.enter_world(&event.to_world);
        }
        Box::pin(async {})
    }
}

impl EventRwHandler<PlayerCustomPayloadEvent> for Axiom {
    fn handle<'a>(
        &'a self,
        server: &'a Arc<Server>,
        event: &'a mut PlayerCustomPayloadEvent,
    ) -> BoxFuture<'a, ()> {
        let context = self.context(server, &event.player);
        if event.channel == REGISTER {
            context.register_channels(&event.data);
        } else if event.channel.starts_with("axiom:") {
            context.receive(&event.channel, &event.data);
        }
        Box::pin(async {})
    }
}

impl EventRwHandler<ServerTickStartEvent> for Axiom {
    fn handle<'a>(
        &'a self,
        server: &'a Arc<Server>,
        _: &'a mut ServerTickStartEvent,
    ) -> BoxFuture<'a, ()> {
        self.tick(server);
        Box::pin(async {})
    }
}
