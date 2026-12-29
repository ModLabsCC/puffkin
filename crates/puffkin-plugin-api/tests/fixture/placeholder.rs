//! A plugin with placeholders, for the tests of the host

// The component exports only link on wasm, so on native targets this example is empty
#![cfg(target_family = "wasm")]

use puffkin_plugin_api::{
    Context, IpcMessage, Plugin, PluginId, PluginMetadata, Result, events, placeholders,
    register_plugin, text::TextComponent,
};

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
            description: "Has placeholders for tests".into(),
            dependencies: Vec::new(),
            permissions: Vec::new(),
        }
    }

    async fn on_load(&self, _context: Context) -> Result<()> {
        placeholders::register("echo", async |request| {
            let name = request.player.map(|player| player.get_name());
            let name = name.unwrap_or_else(|| "nobody".into());
            Some(format!("{name}:{}", request.argument?))
        })?;
        placeholders::register("own", async |request| {
            let text = TextComponent::text("[%fixture_echo_own%]");
            Some(placeholders::fill(request.player.as_ref(), text).await)
        })?;
        let removed = placeholders::register("removed", async |_| Some("still here"))?;
        events::unregister_event_handler(removed);
        match placeholders::register("a b", async |_| Some("")) {
            Ok(_) => Err("a name with a space is no name".into()),
            Err(_) => Ok(()),
        }
    }

    async fn handle_ipc_message(&self, _from: PluginId, text: IpcMessage) -> Result<IpcMessage> {
        let text = TextComponent::text(&String::from_utf8_lossy(&text));
        Ok(placeholders::fill(None, text).await.get_text().into())
    }
}

register_plugin!(Fixture);
