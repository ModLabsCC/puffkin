//! Shows the skins of Bedrock players to Java players.
//!
//! A native version of the plugin `BetterGeyserSkins`. The file format in [`cpm`] is the one of
//! tom5454's Customizable Player Models, which is under the MIT license, see `LICENSE-CPM`.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

mod api;
mod cache;
mod converter;
mod cpm;
#[cfg(test)]
mod tests;

use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU32, Ordering},
    },
};

use puffkin_core::{
    entity::player::Player,
    net::bedrock::skin::SkinLogin,
    plugin::{
        BoxFuture, EventPriority, EventRwHandler,
        player::{
            player_custom_payload::PlayerCustomPayloadEvent, player_join::PlayerJoinEvent,
            player_leave::PlayerLeaveEvent, player_login::PlayerLoginEvent,
        },
        server::server_tick_start::ServerTickStartEvent,
    },
    server::Server,
};
use tracing::error;

use crate::{converter::Converter, cpm::Cpm};

/// The channel on which both sides tell what they listen to.
const REGISTER: &str = "minecraft:register";
const CACHE_FOLDER: &str = "cache/bedrock-skins";
/// Ticks between two checks of what players see.
const CHECK_INTERVAL: u32 = 20;

struct BedrockSkins {
    /// `None` if the config has no valid API.
    converter: Option<Arc<Converter>>,
    /// `None` if it is turned off.
    cpm: Option<Arc<Cpm>>,
    ticks: AtomicU32,
}

/// Shows the skins of Bedrock players to Java players on this server.
pub fn register(server: &Arc<Server>) {
    register_with_cache(server, CACHE_FOLDER.into());
}

fn register_with_cache(server: &Arc<Server>, cache: PathBuf) {
    let config = &server.advanced_config.networking.bedrock.skins;
    let converter = Converter::new(&config.api_url, cache);
    let skins = Arc::new(BedrockSkins {
        converter: converter
            .inspect_err(|error| {
                error!("Can't use the API for the skins of Bedrock players: {error}");
            })
            .ok()
            .map(Arc::new),
        cpm: (config.cpm_models).then(|| Arc::new(Cpm::new(config.persona_url.as_deref()))),
        ticks: AtomicU32::new(0),
    });
    let events = &server.plugin_manager;
    let priority = EventPriority::Normal;
    events.register_blocking::<PlayerLoginEvent, _>(skins.clone(), priority.clone(), None);
    events.register_blocking::<PlayerJoinEvent, _>(skins.clone(), priority.clone(), None);
    events.register_blocking::<PlayerLeaveEvent, _>(skins.clone(), priority.clone(), None);
    events.register_blocking::<ServerTickStartEvent, _>(skins.clone(), priority.clone(), None);
    if skins.cpm.is_some() {
        events.register_blocking::<PlayerCustomPayloadEvent, _>(skins, priority, None);
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the player logged in with, if it has a valid Xbox account.
fn skin_login(player: &Player) -> Option<Arc<SkinLogin>> {
    let login = player.client.bedrock()?.skin_login.load_full()?;
    let is_id = (1..=20).contains(&login.xuid.len())
        && login.xuid.bytes().all(|byte| byte.is_ascii_digit());
    is_id.then_some(login)
}

impl EventRwHandler<PlayerLoginEvent> for BedrockSkins {
    fn handle<'a>(
        &'a self,
        _: &'a Arc<Server>,
        event: &'a mut PlayerLoginEvent,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async {
            if let Some(converter) = &self.converter
                && let Some(login) = skin_login(&event.player)
            {
                converter.login(&event.player, &login).await;
            }
        })
    }
}

impl EventRwHandler<PlayerJoinEvent> for BedrockSkins {
    fn handle<'a>(
        &'a self,
        _: &'a Arc<Server>,
        event: &'a mut PlayerJoinEvent,
    ) -> BoxFuture<'a, ()> {
        let player = &event.player;
        let login = skin_login(player);
        if let Some(client) = player.client.bedrock() {
            // These are credentials, so the client doesn't keep them.
            client.skin_login.store(None);
        }
        if let Some(cpm) = &self.cpm {
            cpm.join(player, login.as_deref());
        }
        if let Some(converter) = &self.converter
            && let Some(login) = login
        {
            converter.join(player, login);
        }
        Box::pin(async {})
    }
}

impl EventRwHandler<PlayerLeaveEvent> for BedrockSkins {
    fn handle<'a>(
        &'a self,
        _: &'a Arc<Server>,
        event: &'a mut PlayerLeaveEvent,
    ) -> BoxFuture<'a, ()> {
        if let Some(converter) = &self.converter {
            converter.leave(&event.player);
        }
        if let Some(cpm) = &self.cpm {
            cpm.leave(&event.player);
        }
        Box::pin(async {})
    }
}

impl EventRwHandler<PlayerCustomPayloadEvent> for BedrockSkins {
    fn handle<'a>(
        &'a self,
        _: &'a Arc<Server>,
        event: &'a mut PlayerCustomPayloadEvent,
    ) -> BoxFuture<'a, ()> {
        if let Some(cpm) = &self.cpm
            && event.channel.starts_with(cpm::CHANNELS)
        {
            cpm.receive(&event.player, &event.channel, &event.data);
        }
        Box::pin(async {})
    }
}

impl EventRwHandler<ServerTickStartEvent> for BedrockSkins {
    fn handle<'a>(
        &'a self,
        server: &'a Arc<Server>,
        _: &'a mut ServerTickStartEvent,
    ) -> BoxFuture<'a, ()> {
        let tick = self.ticks.fetch_add(1, Ordering::Relaxed);
        if tick.is_multiple_of(CHECK_INTERVAL) {
            if let Some(converter) = &self.converter {
                converter.tick(server);
            }
            if let Some(cpm) = &self.cpm {
                cpm.tick(server);
            }
        }
        Box::pin(async {})
    }
}
