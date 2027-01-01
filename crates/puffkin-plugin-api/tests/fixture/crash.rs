//! A plugin that crashes when it is told to, for the tests of the host

// The component exports only link on wasm, so on native targets this example is empty
#![cfg(target_family = "wasm")]

use puffkin_plugin_api::{
    Context, IpcMessage, Menu, Plugin, PluginId, PluginMetadata, Result, register_plugin,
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
            description: "Crashes for tests".into(),
            dependencies: Vec::new(),
            permissions: Vec::new(),
        }
    }

    /// Opens a menu for everyone who is online
    async fn on_load(&self, context: Context) -> Result<()> {
        for player in context.get_server().get_all_players() {
            Menu::new("Shop", 1).open(&player).await;
        }
        Ok(())
    }

    async fn handle_ipc_message(&self, _from: PluginId, _: IpcMessage) -> Result<IpcMessage> {
        std::process::abort()
    }
}

register_plugin!(Fixture);
