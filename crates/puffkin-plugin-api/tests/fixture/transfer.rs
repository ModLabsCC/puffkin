//! A plugin that covers the way of players to another server, for the tests of the host
//!
//! Its glyph fills the screen with a resource pack that has a large bitmap in the font `fade:black`

// The component exports only link on wasm, so on native targets this example is empty
#![cfg(target_family = "wasm")]

use std::{sync::OnceLock, time::Duration};

use puffkin_plugin_api::{
    Context, IpcMessage, Player, Plugin, PluginId, PluginMetadata, Result, Server, TextComponent,
    Transfer,
    host::sounds::{Sound, SoundCategory},
    register_plugin, scheduler,
    transfer::{self, TransferError},
};

const FADE_TICKS: i32 = 10;
const LONG: i32 = 20 * 20;

static SERVER: OnceLock<Server> = OnceLock::new();

fn cover(player: &Player, fade_in: i32, stay: i32, fade_out: i32, sound: Sound) {
    let black = TextComponent::text("\u{E000}").font("fade:black");
    player.send_title_animation(fade_in, stay, fade_out);
    player.show_title(black);
    player.play_sound(sound, SoundCategory::Master, 1.0, 1.0);
}

struct Fixture;

impl Plugin for Fixture {
    fn new() -> Self {
        Self
    }

    fn metadata(&self) -> PluginMetadata {
        PluginMetadata {
            name: "Fade".into(),
            version: "0.0.0".into(),
            authors: Vec::new(),
            description: "Fades to black on the way to another server".into(),
            dependencies: Vec::new(),
            permissions: Vec::new(),
        }
    }

    async fn on_load(&self, context: Context) -> Result<()> {
        SERVER.get_or_init(|| context.get_server());
        transfer::on_departure(async |departure| {
            if departure.data == b"stay" {
                let _ = departure.cancel();
                return;
            }
            cover(
                &departure.player,
                FADE_TICKS,
                LONG,
                0,
                Sound::BlockPortalTravel,
            );
            scheduler::wait(Duration::from_millis(500)).await;
            let data = [&departure.data[..], b" black"].concat();
            let _ = departure.set_data(&data);
        });
        transfer::on_arrival(async |player, arrival| {
            let way = arrival.way;
            let data = String::from_utf8_lossy(&arrival.data);
            tracing::info!("{} arrived with {data:?}: {way:?}", player.get_name());
            cover(&player, 0, 0, FADE_TICKS, Sound::EntityPlayerLevelup);
        });
        Ok(())
    }

    /// Sends Alex to an address, and answers with how that went
    async fn handle_ipc_message(&self, _from: PluginId, host: IpcMessage) -> Result<IpcMessage> {
        let server = SERVER.get().ok_or("on_load did not run")?;
        let alex = server.get_player_by_name("Alex").ok_or("Alex is gone")?;
        let host = String::from_utf8(host).map_err(|error| error.to_string())?;
        let result = match alex.transfer_with(Transfer::new(host, 25565)).await {
            Ok(way) => format!("{way:?}"),
            Err(TransferError::Refused(reason)) => reason.get_text(),
            Err(error) => format!("{error:?}"),
        };
        Ok(format!("{result} {:?}", alex.get_arrival().is_some()).into())
    }
}

register_plugin!(Fixture);
