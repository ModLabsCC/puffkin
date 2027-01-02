//! A plugin that only lets players in who have a ticket, for the tests of the host

// The component exports only link on wasm, so on native targets this example is empty
#![cfg(target_family = "wasm")]

use puffkin_plugin_api::{
    Context, Plugin, PluginMetadata, Result, TextComponent, events::PlayerLoginEvent,
    register_plugin,
};

const TICKET: &str = "lobby:ticket";

struct Fixture;

impl Plugin for Fixture {
    fn new() -> Self {
        Self
    }

    fn metadata(&self) -> PluginMetadata {
        PluginMetadata {
            name: "Door".into(),
            version: "0.0.0".into(),
            authors: Vec::new(),
            description: "Asks for a ticket".into(),
            dependencies: Vec::new(),
            permissions: Vec::new(),
        }
    }

    async fn on_load(&self, context: Context) -> Result<()> {
        context.listen_mut::<PlayerLoginEvent>(async |_server, event| {
            let Some(game) = event.player.as_java() else {
                return;
            };
            let refused = match game.get_cookie(TICKET.into()).await {
                // It only counts once
                Ok(Some(ticket)) if ticket == b"valid" => game.store_cookie(TICKET, b"used").err(),
                Ok(ticket) => Some(format!("Not valid: {ticket:?}")),
                Err(error) => Some(error),
            };
            event.cancelled = refused.is_some();
            event.kick_message = TextComponent::text(&refused.unwrap_or_default());
        });
        Ok(())
    }
}

register_plugin!(Fixture);
