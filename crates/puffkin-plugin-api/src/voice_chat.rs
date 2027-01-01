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
//! # On several servers
//!
//! A [`shared`](VoiceChannel::shared) channel is one channel on all servers of a network that
//! [the settings](https://github.com/ModLabsCC/puffkin/blob/main/docs/shared-voice-channels.md)
//! connect. Each server adds its own players
//!
//! ```rust,ignore
//! let red = VoiceChannel::new("team:red").shared().shown_as("Team Red");
//! context.listen::<PlayerJoinEvent>(async move |_, join| {
//!     red.add(&join.player);
//!     for member in red.get_all_members() {
//!         // member.name, member.is_speaking, and member.player if they are here
//!     }
//! });
//! ```
//!
//! # What players see
//!
//! Without [`shown_as`](VoiceChannel::shown_as), nothing tells players who is in a channel. With it,
//! the mod shows the channel like one of its own groups: the heads of everyone in it, who speaks, and
//! how loud each of them is
//!
//! The mod only shows one group. Of several channels, that is the last one a player was added to. A
//! player can't leave a channel, but they can still choose a group of the mod. That one is shown then,
//! and they stay in the channel and hear it. Once they leave the group, the mod shows the channel again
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
    host::{
        uuid::Uuid,
        voice_chat::{self as host, ChannelOptions, ChannelRole, VoiceChange},
    },
};

/// Players who hear each other at any distance and in every world, see the [module docs](self)
///
/// It has no list of its own, so two with the same name are the same channel. Other plugins can't get
/// into it
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VoiceChannel {
    name: String,
    is_private: bool,
    is_shared: bool,
    shown_as: Option<String>,
}

/// Somebody in a [`VoiceChannel`]
#[derive(Debug)]
pub struct ChannelMember {
    pub id: Uuid,
    pub name: String,
    pub speaks: bool,
    pub listens: bool,
    /// Whether they speak right now
    pub is_speaking: bool,
    /// `None` if they are on another server
    pub player: Option<Player>,
}

impl VoiceChannel {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            is_private: false,
            is_shared: false,
            shown_as: None,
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

    /// Makes it one channel with those of the same name on the other servers of the network
    ///
    /// It has to be the same plugin there, and its channel has to be shared too. If the servers are not
    /// connected, it is a channel like any other. A player can be in 100 shared channels at once. It has
    /// an effect on those who are added afterwards
    #[must_use]
    pub const fn shared(mut self) -> Self {
        self.is_shared = true;
        self
    }

    /// Lets the mod show the channel like a group with this name, see [the module](self#what-players-see)
    ///
    /// About 24 characters fit. It has an effect on those who are added afterwards
    #[must_use]
    pub fn shown_as(mut self, name: impl Into<String>) -> Self {
        self.shown_as = Some(name.into());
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
        let options = ChannelOptions {
            is_shared: self.is_shared,
            shown_as: self.shown_as.clone(),
        };
        host::join_channel_with(player, &self.name, role, &options);
    }

    /// Returns whether the player was in the channel
    pub fn remove(&self, player: &Player) -> bool {
        host::leave_channel(player, &self.name)
    }

    /// Removes everyone who is on this server
    pub fn close(&self) {
        for player in self.get_members() {
            self.remove(&player);
        }
    }

    #[must_use]
    pub fn get_name(&self) -> &str {
        &self.name
    }

    /// The players of this server who speak or listen here
    #[must_use]
    pub fn get_members(&self) -> Vec<Player> {
        host::get_channel_members(&self.name)
    }

    /// Everyone who speaks or listens here. If the channel is [`shared`](Self::shared), that includes
    /// those on other servers
    ///
    /// Somebody who leaves another server stays in it for up to 10 seconds, because they can be on
    /// their way to the next one
    #[must_use]
    pub fn get_all_members(&self) -> Vec<ChannelMember> {
        let members = host::get_all_channel_members(&self.name, self.is_shared);
        let members = members.into_iter().map(|member| ChannelMember {
            id: member.id,
            name: member.name,
            speaks: member.speaks,
            listens: member.listens,
            is_speaking: member.is_speaking,
            player: member.player,
        });
        members.collect()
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
