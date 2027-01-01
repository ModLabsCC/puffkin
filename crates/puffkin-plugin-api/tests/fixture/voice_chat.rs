//! A plugin that uses the voice chat, for the tests of the host

// The component exports only link on wasm, so on native targets this example is empty
#![cfg(target_family = "wasm")]

use std::sync::{Mutex, OnceLock};

use puffkin_plugin_api::{
    Context, IpcMessage, Player, Plugin, PluginId, PluginMetadata, Result, Server, VoiceChannel,
    events, register_plugin, voice_chat,
};

static SERVER: OnceLock<Server> = OnceLock::new();
static EVENTS: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn remember(change: &str, player: &Player) {
    if let Ok(mut events) = EVENTS.lock() {
        events.push(format!("{} {change}", player.get_name()));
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
            description: "Uses the voice chat for tests".into(),
            dependencies: Vec::new(),
            permissions: Vec::new(),
        }
    }

    async fn on_load(&self, context: Context) -> Result<()> {
        SERVER.get_or_init(|| context.get_server());
        voice_chat::on_connect(async |player| remember("connected", &player));
        voice_chat::on_disconnect(async |player| remember("disconnected", &player));
        voice_chat::on_start_speaking(async |player| remember("started", &player));
        voice_chat::on_stop_speaking(async |player| remember("stopped", &player));
        let removed = voice_chat::on_connect(async |player| remember("removed", &player));
        events::unregister_event_handler(removed);
        Ok(())
    }

    /// Takes an action, and answers with what is true for Alex then
    async fn handle_ipc_message(&self, _from: PluginId, action: IpcMessage) -> Result<IpcMessage> {
        let server = SERVER.get().ok_or("on_load did not run")?;
        let alex = server.get_player_by_name("Alex").ok_or("Alex is gone")?;
        let call = VoiceChannel::new("call").private();
        match action.as_slice() {
            b"add" => call.add(&alex),
            b"listen" => VoiceChannel::new("call").add_listener(&alex),
            b"remove" => return Ok(call.remove(&alex).to_string().into()),
            b"close" => call.close(),
            b"mute" => voice_chat::mute(&alex),
            b"unmute" => voice_chat::unmute(&alex),
            b"team" => {
                let team = VoiceChannel::new("team").shared().shown_as("Team Red");
                team.add(&alex);
                let members = team.get_all_members();
                let member = members.first().ok_or("nobody is in the team")?;
                let is_here = member
                    .player
                    .as_ref()
                    .is_some_and(|player| player.get_name() == "Alex");
                return Ok(format!("{} {is_here}", member.name).into());
            }
            _ => {
                let mut events = EVENTS.lock().map_err(|error| error.to_string())?;
                return Ok(std::mem::take(&mut *events).join(", ").into());
            }
        }
        let members: Vec<_> = call.get_members().iter().map(Player::get_name).collect();
        let (is_muted, is_connected) = (
            voice_chat::is_muted(&alex),
            voice_chat::is_connected(&alex) || voice_chat::is_speaking(&alex),
        );
        Ok(format!("{members:?} muted: {is_muted}, connected: {is_connected}").into())
    }
}

register_plugin!(Fixture);
