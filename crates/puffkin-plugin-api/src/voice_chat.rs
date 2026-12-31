//! The voice chat between players with the mod Simple Voice Chat
//!
//! ```rust,ignore
//! // Everyone in the red team hears each other, wherever they are
//! let red = VoiceChannel::new("team:red");
//! red.add(&player);
//!
//! // A phone call that nobody nearby can listen to
//! let call = VoiceChannel::new("call:1").private();
//! call.add(&caller);
//! call.add(&called);
//!
//! voice_chat::on_start_speaking(async |player| {
//!     player.show_actionbar("<green>You are on air".into());
//! });
//! ```
//!
//! Without a plugin, players hear those nearby and those in a group that they join themselves
//!
//! # Who can take part
//!
//! [`is_connected`] says it: Java players with the mod who have not turned the voice chat off. You can
//! also add the others to a channel and mute them. That counts as soon as they connect
//!
//! Without the permission `voicechat:speak` or `voicechat:listen`, a player also can't speak or listen
//! in a channel
//!
//! # When it ends
//!
//! Channels and mutes end when a player leaves the server, and when the plugin unloads. To keep them,
//! set them again when the player joins

use crate::{
    Player, events,
    host::voice_chat::{self as host, ChannelRole, VoiceChange},
};

/// Players who hear each other at any distance and in every world, see the [module docs](self)
///
/// It has no list of its own, so two with the same name are the same channel. Other plugins can't get
/// into it
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VoiceChannel {
    name: String,
    is_private: bool,
}

impl VoiceChannel {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            is_private: false,
        }
    }

    /// Lets only the channel hear those who speak in it
    ///
    /// Without this, players nearby and in the same group hear them as well. It has an effect on those
    /// who are added afterwards
    #[must_use]
    pub const fn private(mut self) -> Self {
        self.is_private = true;
        self
    }

    /// Lets a player speak and listen
    ///
    /// A player can be in several channels. What they say goes to all of them
    pub fn add(&self, player: &Player) {
        self.join(player, true, true);
    }

    /// Lets a player only listen, such as to a radio station. If they could speak here, that ends
    pub fn add_listener(&self, player: &Player) {
        self.join(player, false, true);
    }

    /// Lets a player only speak. If they could listen here, that ends
    pub fn add_speaker(&self, player: &Player) {
        self.join(player, true, false);
    }

    fn join(&self, player: &Player, speaks: bool, listens: bool) {
        let role = ChannelRole {
            speaks,
            listens,
            is_private: self.is_private,
        };
        host::join_channel(player, &self.name, role);
    }

    /// Returns whether the player was in the channel
    pub fn remove(&self, player: &Player) -> bool {
        host::leave_channel(player, &self.name)
    }

    /// Removes everyone
    pub fn close(&self) {
        for player in self.get_members() {
            self.remove(&player);
        }
    }

    #[must_use]
    pub fn get_name(&self) -> &str {
        &self.name
    }

    /// Everyone who speaks or listens here
    #[must_use]
    pub fn get_members(&self) -> Vec<Player> {
        host::get_channel_members(&self.name)
    }
}

/// Whether a player has the mod, is connected with it and has not turned the voice chat off
#[must_use]
pub fn is_connected(player: &Player) -> bool {
    host::is_connected(player)
}

/// Whether a player speaks, so that others can hear them
#[must_use]
pub fn is_speaking(player: &Player) -> bool {
    host::is_speaking(player)
}

/// Lets nobody hear a player, also in channels and groups
///
/// The mod does not show it to them, so tell them. If several plugins mute a player, they can speak
/// once all of them have called [`unmute`]
pub fn mute(player: &Player) {
    host::set_muted(player, true);
}

/// Takes back that this plugin muted a player
pub fn unmute(player: &Player) {
    host::set_muted(player, false);
}

/// Whether any plugin muted a player
#[must_use]
pub fn is_muted(player: &Player) -> bool {
    host::is_muted(player)
}

/// Runs the handler when a player can speak and hear, a moment after they joined
///
/// [`unregister_event_handler`](crate::events::unregister_event_handler) takes the returned id
pub fn on_connect(handler: impl AsyncFn(Player) + Send + Sync + 'static) -> u32 {
    listen(VoiceChange::Connected, handler)
}

/// Runs the handler when a player loses the connection, turns the voice chat off or leaves the server
///
/// [`unregister_event_handler`](crate::events::unregister_event_handler) takes the returned id
pub fn on_disconnect(handler: impl AsyncFn(Player) + Send + Sync + 'static) -> u32 {
    listen(VoiceChange::Disconnected, handler)
}

/// Runs the handler when others can hear that a player starts to speak
///
/// It does not run for a player who is muted or lacks the permission
///
/// [`unregister_event_handler`](crate::events::unregister_event_handler) takes the returned id
pub fn on_start_speaking(handler: impl AsyncFn(Player) + Send + Sync + 'static) -> u32 {
    listen(VoiceChange::StartedSpeaking, handler)
}

/// Runs the handler when a player stops speaking, also because they are muted or leave
///
/// [`unregister_event_handler`](crate::events::unregister_event_handler) takes the returned id
pub fn on_stop_speaking(handler: impl AsyncFn(Player) + Send + Sync + 'static) -> u32 {
    listen(VoiceChange::StoppedSpeaking, handler)
}

fn listen(change: VoiceChange, handler: impl AsyncFn(Player) + Send + Sync + 'static) -> u32 {
    let id = events::register_raw(async move |event| {
        if let Ok(event) = event.voice_event() {
            handler(event.player).await;
        }
    });
    host::register_handler(id, change);
    id
}
