//! A plugin that changes what the server list shows, for the tests of the host

// The component exports only link on wasm, so on native targets this example is empty
#![cfg(target_family = "wasm")]

use puffkin_plugin_api::{
    Context, EventPriority, Plugin, PluginMetadata, Result, Server,
    events::{EventHandler, EventRef, ListedPlayer, ServerListPingEvent},
    host::uuid::Uuid,
    register_plugin,
};

/// Hides Alex, and adds a line that is not a player
struct Hide;

impl EventHandler<ServerListPingEvent> for Hide {
    async fn handle(&self, _server: Server, event: EventRef<'_, ServerListPingEvent>) {
        let Ok(mut players) = event.listed_players() else {
            return;
        };
        players.retain(|player| player.name != "Alex");
        players.push(ListedPlayer {
            name: "and friends".into(),
            id: Uuid { high: 0, low: 0 },
        });
        let _ = event.set_listed_players(&players);
        let _ = event.update(|event| event.num_players -= 1);
    }
}

/// Only watches, so it may not change anything
struct Watch;

impl EventHandler<ServerListPingEvent> for Watch {
    async fn handle(&self, _server: Server, event: EventRef<'_, ServerListPingEvent>) {
        let _ = event.set_listed_players(&[]);
    }
}

struct Fixture;

impl Plugin for Fixture {
    fn new() -> Self {
        Self
    }

    fn metadata(&self) -> PluginMetadata {
        PluginMetadata {
            name: "Fixture".into(),
            version: "0.0.0".into(),
            authors: Vec::new(),
            description: "Changes the server list for tests".into(),
            dependencies: Vec::new(),
            permissions: Vec::new(),
        }
    }

    async fn on_load(&self, context: Context) -> Result<()> {
        context.register_event_handler(Hide, EventPriority::Normal, true);
        context.register_event_handler(Watch, EventPriority::Normal, false);
        Ok(())
    }
}

register_plugin!(Fixture);
