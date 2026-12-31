use wasmtime::component::Resource;

use crate::{
    RequireServer,
    common::check_plugin_id,
    events::dialog::protocol_dialog_from_wasm,
    puffkin::plugin::{dialog_registry::Host, java_dialogs::Dialog, player::Player as WitPlayer},
    state::PluginHostState,
};

impl Host for PluginHostState {
    fn register(&mut self, name: String, dialog: Dialog) -> wasmtime::Result<Result<(), String>> {
        if let Err(error) = check_plugin_id("dialog", &name) {
            return Ok(Err(error));
        }
        let dialog = protocol_dialog_from_wasm(self, &dialog);
        let manager = &self.require_server()?.datapack_manager;
        Ok(manager.register_dialog(&name, &dialog))
    }

    fn set_quick_actions(
        &mut self,
        player: Resource<WitPlayer>,
        dialogs: Vec<String>,
    ) -> wasmtime::Result<Result<(), String>> {
        let dialogs = dialogs.iter().map(String::as_str).collect::<Vec<_>>();
        Ok(self.get(&player)?.set_quick_actions(&dialogs))
    }

    fn set_pause_screen_additions(
        &mut self,
        player: Resource<WitPlayer>,
        dialogs: Vec<String>,
    ) -> wasmtime::Result<Result<(), String>> {
        let dialogs = dialogs.iter().map(String::as_str).collect::<Vec<_>>();
        Ok(self.get(&player)?.set_pause_screen_additions(&dialogs))
    }

    fn has_quick_actions_key(&mut self, player: Resource<WitPlayer>) -> wasmtime::Result<bool> {
        Ok(self.get(&player)?.has_quick_actions_key())
    }
}
