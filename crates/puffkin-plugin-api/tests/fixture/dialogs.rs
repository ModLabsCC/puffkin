//! A plugin with a menu on the key for quick actions, for the tests of the host

// The component exports only link on wasm, so on native targets this example is empty
#![cfg(target_family = "wasm")]

use puffkin_plugin_api::{
    Context, Plugin, PluginMetadata, Result,
    events::PlayerJoinEvent,
    java_dialog::{self, ActionButton, Dialog, DialogType},
    register_plugin,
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
            description: "Opens dialogs for tests".into(),
            dependencies: Vec::new(),
            permissions: Vec::new(),
        }
    }

    async fn on_load(&self, context: Context) -> Result<()> {
        let menu = Dialog {
            buttons: vec![ActionButton::new("Survival", "fixture:join/survival")],
            ..Dialog::new("Where to?", DialogType::MultiAction)
        };
        java_dialog::register("fixture:menu", menu)?;
        java_dialog::register("menu", Dialog::new("No name", DialogType::Notice)).unwrap_err();
        context.listen_mut::<PlayerJoinEvent>(async |_server, join| {
            assert!(join.player.has_quick_actions_key());
            let key = join.player.set_quick_actions(&["fixture:menu"]);
            let pause = join.player.set_pause_screen_additions(&["fixture:gone"]);
            join.join_message = format!("{key:?} {pause:?}").as_str().into();
        });
        Ok(())
    }
}

register_plugin!(Fixture);
