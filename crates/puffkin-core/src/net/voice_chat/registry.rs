use std::{
    collections::HashMap,
    net::SocketAddr,
    sync::{Arc, Weak},
    time::{Duration, Instant},
};

use puffkin_protocol::voice_chat::{GroupType, channel::PlayerState, datagram::Secret};
use uuid::Uuid;

use crate::{
    entity::player::Player, net::packet_limiter::PacketRateLimiter,
    plugin::api::events::player::VoiceChatChange,
};

use self::shared::{Network, Streams};

mod remote;
mod shared;
mod views;

pub use self::{
    remote::SILENCE,
    views::{ShownChannel, View},
};

/// Keep-alives a client can miss before its connection times out.
const MISSED_KEEP_ALIVES: u32 = 10;
const NOTICE_INTERVAL: Duration = Duration::from_secs(30);
/// Without sound for this long, a player no longer speaks. The packet that says so can get lost.
const SPEECH_TIMEOUT: Duration = Duration::from_millis(500);

/// A speaking client sends 50 packets per second.
const MAX_AUDIO_RATE: f64 = 100.0;
const AUDIO_BURST: f64 = 500.0;
/// Seconds over which the message rate is averaged.
const MESSAGE_WINDOW: f64 = 5.0;

/// How a receiver hears a sender.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// Everywhere, because both are in the same group or in a channel of a plugin.
    Direct,
    /// Only nearby.
    Proximity,
}

pub struct Group {
    pub id: Uuid,
    pub name: String,
    pub password: Option<String>,
    pub kind: GroupType,
}

#[derive(Debug, PartialEq, Eq)]
pub enum JoinGroup {
    Joined {
        /// The previous group, if it is empty now.
        removed: Option<Uuid>,
    },
    AlreadyMember,
    WrongPassword,
    Unknown,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Check {
    Connected,
    AlreadyConnected,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VoicePermissions {
    pub speak: bool,
    pub listen: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notice {
    Speak,
    Listen,
}

/// A channel of a plugin. It exists while somebody is in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Channel {
    /// The name of the plugin.
    pub owner: String,
    /// Unique among the channels of the plugin.
    pub name: String,
}

/// What a player does in a [`Channel`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChannelRole {
    pub speaks: bool,
    pub listens: bool,
    /// Whether a player who speaks here is only heard in channels, and not by those nearby or in
    /// their group.
    pub is_private: bool,
    /// Whether it is one channel with those of the same plugin and name on other servers.
    pub is_shared: bool,
    /// The name under which the mod shows the channel to the player, like one of its groups.
    pub shown_as: Option<String>,
}

/// A player in a [`Channel`].
struct Membership {
    channel: Channel,
    role: ChannelRole,
    /// What other servers call the channel, if they share it.
    number: Option<u64>,
}

/// What plugins have to be told about a player.
#[derive(Debug)]
pub struct Change {
    pub id: Uuid,
    pub player: Weak<Player>,
    pub kind: VoiceChatChange,
}

struct Session {
    secret: Arc<Secret>,
    address: Option<SocketAddr>,
    /// Last keep-alive, or `None` until the connection is established.
    last_seen: Option<Instant>,
}

impl Session {
    fn is_connected_from(&self, from: SocketAddr) -> bool {
        self.last_seen.is_some() && self.address == Some(from)
    }

    fn connection(&self) -> Option<(SocketAddr, Arc<Secret>)> {
        self.last_seen?;
        Some((self.address?, self.secret.clone()))
    }
}

struct VoicePlayer {
    /// Tells apart two connections of the same player.
    entity_id: i32,
    player: Weak<Player>,
    state: PlayerState,
    channels: Vec<Membership>,
    /// The plugins that muted this player.
    muted_by: Vec<String>,
    compatible: bool,
    permissions: VoicePermissions,
    speak_notice: Option<Instant>,
    listen_notice: Option<Instant>,
    audio_limiter: PacketRateLimiter,
    message_limiter: PacketRateLimiter,
    joined: Instant,
    /// Whether [`VoiceRegistry::take_overdue`] already returned this player.
    reported: bool,
    session: Option<Session>,
}

impl VoicePlayer {
    /// Whether the player can speak and hear, apart from permissions.
    const fn is_connected(&self) -> bool {
        !self.state.disabled && !self.state.disconnected
    }

    /// Whether `receiver` listens in a channel in which this player speaks.
    fn speaks_in_channel_of(&self, receiver: &Self) -> bool {
        let mut spoken = self.channels.iter().filter(|member| member.role.speaks);
        spoken.any(|Membership { channel, .. }| {
            let mut heard = receiver.channels.iter();
            heard.any(|member| member.role.listens && member.channel == *channel)
        })
    }

    fn is_private(&self) -> bool {
        let mut roles = self.channels.iter().map(|member| &member.role);
        roles.any(|role| role.speaks && role.is_private)
    }

    fn is_in(&self, channel: &Channel) -> bool {
        let mut channels = self.channels.iter();
        channels.any(|member| member.channel == *channel)
    }
}

/// Who is connected to voice chat, and who hears whom.
pub struct VoiceRegistry {
    timeout: Duration,
    /// Messages per second, or a negative number for no limit.
    message_rate: f64,
    players: HashMap<Uuid, VoicePlayer>,
    groups: HashMap<Uuid, Group>,
    /// Who speaks, and when their last sound arrived.
    speaking: HashMap<Uuid, Instant>,
    changes: Vec<Change>,
    streams: Streams,
    /// Set if this server shares channels with others.
    network: Option<Network>,
}

impl VoiceRegistry {
    pub fn new(keep_alive: Duration, message_rate: f64) -> Self {
        Self {
            timeout: keep_alive * MISSED_KEEP_ALIVES,
            message_rate,
            players: HashMap::new(),
            groups: HashMap::new(),
            speaking: HashMap::new(),
            changes: Vec::new(),
            streams: Streams::default(),
            network: None,
        }
    }

    /// Returns the group that is empty now if this replaces an older connection.
    pub fn add_player(
        &mut self,
        id: Uuid,
        entity_id: i32,
        name: String,
        player: Weak<Player>,
    ) -> Option<Uuid> {
        if self.is_connected(id) {
            self.connection_changed(id, false);
        }
        self.leave_network(id);
        let player = VoicePlayer {
            entity_id,
            player,
            state: PlayerState {
                id,
                name,
                disabled: false,
                disconnected: true,
                group: None,
            },
            channels: Vec::new(),
            muted_by: Vec::new(),
            compatible: false,
            permissions: VoicePermissions {
                speak: true,
                listen: true,
            },
            speak_notice: None,
            listen_notice: None,
            audio_limiter: PacketRateLimiter::new(true, MAX_AUDIO_RATE, AUDIO_BURST),
            message_limiter: PacketRateLimiter::new(
                true,
                self.message_rate,
                self.message_rate * MESSAGE_WINDOW,
            ),
            joined: Instant::now(),
            reported: false,
            session: None,
        };
        let previous = self.players.insert(id, player)?;
        self.remove_if_empty(previous.state.group)
    }

    /// Returns `None` unless `entity_id` is the current connection. The inner value is the group
    /// that is empty now.
    #[expect(
        clippy::option_option,
        reason = "a stale connection differs from one without a group"
    )]
    pub fn remove_player(&mut self, id: Uuid, entity_id: i32) -> Option<Option<Uuid>> {
        if self.players.get(&id)?.entity_id != entity_id {
            return None;
        }
        if self.is_connected(id) {
            self.connection_changed(id, false);
        }
        self.leave_network(id);
        let player = self.players.remove(&id)?;
        Some(self.remove_if_empty(player.state.group))
    }

    pub fn set_compatible(&mut self, id: Uuid) {
        if let Some(player) = self.players.get_mut(&id) {
            player.compatible = true;
        }
    }

    pub fn is_compatible(&self, id: Uuid) -> bool {
        self.players
            .get(&id)
            .is_some_and(|player| player.compatible)
    }

    /// Players who joined `limit` ago without a compatible mod. Returns each of them once.
    pub fn take_overdue(&mut self, limit: Duration, now: Instant) -> Vec<Uuid> {
        let mut overdue = Vec::new();
        for (id, player) in &mut self.players {
            if !player.compatible
                && !player.reported
                && now.saturating_duration_since(player.joined) >= limit
            {
                player.reported = true;
                overdue.push(*id);
            }
        }
        overdue
    }

    pub fn allow_message(&self, id: Uuid) -> bool {
        self.players
            .get(&id)
            .is_none_or(|player| player.message_limiter.check_packet())
    }

    pub fn state(&self, id: Uuid) -> Option<&PlayerState> {
        self.players.get(&id).map(|player| &player.state)
    }

    pub fn states(&self) -> impl Iterator<Item = &PlayerState> + '_ {
        self.players.values().map(|player| &player.state)
    }

    /// The players with the mod.
    pub fn clients(&self) -> impl Iterator<Item = (Uuid, Arc<Player>)> + '_ {
        let players = self.players.iter().filter(|(_, player)| player.compatible);
        players.filter_map(|(id, player)| Some((*id, player.player.upgrade()?)))
    }

    /// A player with the mod.
    pub fn client(&self, id: Uuid) -> Option<Arc<Player>> {
        let player = self.players.get(&id).filter(|player| player.compatible)?;
        player.player.upgrade()
    }

    pub fn groups(&self) -> impl Iterator<Item = &Group> + '_ {
        self.groups.values()
    }

    /// Returns whether the state changed.
    pub fn set_disabled(&mut self, id: Uuid, disabled: bool) -> bool {
        let Some(player) = self.players.get_mut(&id) else {
            return false;
        };
        if std::mem::replace(&mut player.state.disabled, disabled) == disabled {
            return false;
        }
        if !player.state.disconnected {
            self.connection_changed(id, !disabled);
        }
        self.tell_network(id);
        true
    }

    pub fn is_connected(&self, id: Uuid) -> bool {
        self.players.get(&id).is_some_and(VoicePlayer::is_connected)
    }

    fn connection_changed(&mut self, id: Uuid, is_connected: bool) {
        if is_connected {
            self.note(id, VoiceChatChange::Connected);
        } else {
            self.stop_speaking(id);
            self.note(id, VoiceChatChange::Disconnected);
        }
    }

    fn note(&mut self, id: Uuid, kind: VoiceChatChange) {
        if let Some(player) = self.players.get(&id) {
            let player = player.player.clone();
            self.changes.push(Change { id, player, kind });
        }
        self.tell_network(id);
    }

    /// What happened since the last call, in order.
    pub fn take_changes(&mut self) -> Vec<Change> {
        std::mem::take(&mut self.changes)
    }

    /// Remembers that sound of the player arrived which others may hear.
    pub fn speak(&mut self, id: Uuid, now: Instant) {
        if self.is_connected(id) && self.speaking.insert(id, now).is_none() {
            self.note(id, VoiceChatChange::StartedSpeaking);
        }
    }

    pub fn stop_speaking(&mut self, id: Uuid) {
        if self.speaking.remove(&id).is_some() {
            self.note(id, VoiceChatChange::StoppedSpeaking);
        }
    }

    pub fn is_speaking(&self, id: Uuid) -> bool {
        self.speaking.contains_key(&id)
    }

    pub fn is_anyone_speaking(&self) -> bool {
        !self.speaking.is_empty()
    }

    /// Ends the speech of those whose sound stopped arriving.
    pub fn expire_speech(&mut self, now: Instant) {
        let mut silent = Vec::new();
        for (id, last_sound) in &self.speaking {
            if now.saturating_duration_since(*last_sound) >= SPEECH_TIMEOUT {
                silent.push(*id);
            }
        }
        for id in silent {
            self.stop_speaking(id);
        }
    }

    pub fn set_muted(&mut self, plugin: &str, id: Uuid, muted: bool) {
        let Some(player) = self.players.get_mut(&id) else {
            return;
        };
        player.muted_by.retain(|other| other != plugin);
        if muted {
            player.muted_by.push(plugin.to_owned());
            self.stop_speaking(id);
        }
    }

    pub fn is_muted(&self, id: Uuid) -> bool {
        (self.players.get(&id)).is_some_and(|player| !player.muted_by.is_empty())
    }

    /// Puts a player into a channel, or changes what they do there.
    pub fn join_channel(&mut self, channel: Channel, id: Uuid, role: ChannelRole) {
        self.leave_channel(&channel, id);
        let number = self.shared_number(&channel, id, &role);
        if let Some(player) = self.players.get_mut(&id) {
            player.channels.push(Membership {
                channel,
                role,
                number,
            });
            self.arrive_in_network(id);
        }
    }

    /// Returns whether the player was in the channel.
    pub fn leave_channel(&mut self, channel: &Channel, id: Uuid) -> bool {
        let Some(player) = self.players.get_mut(&id) else {
            return false;
        };
        let mut channels = player.channels.iter();
        let Some(index) = channels.position(|member| member.channel == *channel) else {
            return false;
        };
        let left = player.channels.remove(index);
        self.left_channels(id, &[left]);
        true
    }

    pub fn channel_members(&self, channel: &Channel) -> Vec<Weak<Player>> {
        let members = self.players.values().filter(|player| player.is_in(channel));
        members.map(|player| player.player.clone()).collect()
    }

    /// Who is in a channel of a plugin.
    pub fn players_with_channels(&self, plugin: &str) -> Vec<Uuid> {
        let has_channel = |player: &VoicePlayer| {
            let mut channels = player.channels.iter();
            channels.any(|member| member.channel.owner == plugin)
        };
        let players = self
            .players
            .iter()
            .filter(|(_, player)| has_channel(player));
        players.map(|(id, _)| *id).collect()
    }

    /// Takes a player out of all channels of a plugin, and returns those.
    pub fn leave_channels(&mut self, plugin: &str, id: Uuid) -> Vec<Channel> {
        let Some(player) = self.players.get_mut(&id) else {
            return Vec::new();
        };
        let channels = player
            .channels
            .extract_if(.., |member| member.channel.owner == plugin);
        let left: Vec<_> = channels.collect();
        self.left_channels(id, &left);
        left.into_iter().map(|member| member.channel).collect()
    }

    /// Ends the mutes of a plugin.
    pub fn unmute_all(&mut self, plugin: &str) {
        for player in self.players.values_mut() {
            player.muted_by.retain(|other| other != plugin);
        }
    }

    /// Returns `None` if the group is invalid. The inner value is the group that is empty now.
    #[expect(
        clippy::option_option,
        reason = "a refused group differs from leaving none empty"
    )]
    pub fn create_group(&mut self, id: Uuid, group: Group) -> Option<Option<Uuid>> {
        let valid =
            is_valid_name(&group.name) && group.password.as_deref().is_none_or(is_valid_password);
        if !valid || !self.players.contains_key(&id) {
            return None;
        }
        let group_id = group.id;
        self.groups.insert(group_id, group);
        Some(self.move_to_group(id, Some(group_id)))
    }

    pub fn join_group(&mut self, id: Uuid, group: Uuid, password: Option<&str>) -> JoinGroup {
        let (Some(player), Some(target)) = (self.players.get(&id), self.groups.get(&group)) else {
            return JoinGroup::Unknown;
        };
        if player.state.group == Some(group) {
            return JoinGroup::AlreadyMember;
        }
        if target.password.is_some() && target.password.as_deref() != password {
            return JoinGroup::WrongPassword;
        }
        JoinGroup::Joined {
            removed: self.move_to_group(id, Some(group)),
        }
    }

    /// Returns the group if it is empty now.
    pub fn leave_group(&mut self, id: Uuid) -> Option<Uuid> {
        self.move_to_group(id, None)
    }

    fn move_to_group(&mut self, id: Uuid, group: Option<Uuid>) -> Option<Uuid> {
        let player = self.players.get_mut(&id)?;
        let previous = std::mem::replace(&mut player.state.group, group);
        self.remove_if_empty(previous)
    }

    fn remove_if_empty(&mut self, group: Option<Uuid>) -> Option<Uuid> {
        let id = group?;
        if self.states().any(|state| state.group == group) {
            return None;
        }
        self.groups.remove(&id).map(|group| group.id)
    }

    /// Returns `false` if the player already has a session or is unknown.
    pub fn start_session(&mut self, id: Uuid, secret: Arc<Secret>) -> bool {
        let Some(player) = self.players.get_mut(&id) else {
            return false;
        };
        if player.session.is_some() {
            return false;
        }
        player.session = Some(Session {
            secret,
            address: None,
            last_seen: None,
        });
        true
    }

    fn session(&self, id: Uuid) -> Option<&Session> {
        self.players.get(&id)?.session.as_ref()
    }

    fn session_mut(&mut self, id: Uuid) -> Option<&mut Session> {
        self.players.get_mut(&id)?.session.as_mut()
    }

    pub fn secret(&self, id: Uuid) -> Option<Arc<Secret>> {
        self.session(id).map(|session| session.secret.clone())
    }

    /// Remembers where the player sends from, unless the connection is already established.
    pub fn authenticate(&mut self, id: Uuid, claimed: (Uuid, [u8; 16]), from: SocketAddr) -> bool {
        let Some(session) = self.session_mut(id) else {
            return false;
        };
        if claimed.0 != id || !session.secret.matches(&claimed.1) {
            return false;
        }
        if session.last_seen.is_none() {
            session.address = Some(from);
        }
        session.address == Some(from)
    }

    pub fn check_connection(&mut self, id: Uuid, from: SocketAddr, now: Instant) -> Option<Check> {
        let player = self.players.get_mut(&id)?;
        let session = player.session.as_mut()?;
        if session.address != Some(from) {
            return None;
        }
        player.state.disconnected = false;
        if session.last_seen.replace(now).is_some() {
            return Some(Check::AlreadyConnected);
        }
        if !player.state.disabled {
            self.connection_changed(id, true);
        }
        Some(Check::Connected)
    }

    pub fn is_connected_from(&self, id: Uuid, from: SocketAddr) -> bool {
        self.session(id)
            .is_some_and(|session| session.is_connected_from(from))
    }

    pub fn keep_alive(&mut self, id: Uuid, from: SocketAddr, now: Instant) {
        if let Some(session) = self.session_mut(id)
            && session.is_connected_from(from)
        {
            session.last_seen = Some(now);
        }
    }

    pub fn allow_audio(&self, id: Uuid) -> bool {
        self.players
            .get(&id)
            .is_some_and(|player| player.audio_limiter.check_packet())
    }

    /// Drops the sessions of silent players and returns those players.
    pub fn expire(&mut self, now: Instant) -> Vec<Uuid> {
        let mut expired = Vec::new();
        let mut disconnected = Vec::new();
        for (id, player) in &mut self.players {
            let is_silent = player
                .session
                .as_ref()
                .and_then(|session| session.last_seen)
                .is_some_and(|last_seen| now.saturating_duration_since(last_seen) >= self.timeout);
            if is_silent {
                if player.is_connected() {
                    disconnected.push(*id);
                }
                player.session = None;
                player.state.disconnected = true;
                expired.push(*id);
            }
        }
        for id in disconnected {
            self.connection_changed(id, false);
        }
        self.streams.expire(now);
        expired
    }

    /// The established connection of a player.
    pub fn connection(&self, id: Uuid) -> Option<(SocketAddr, Arc<Secret>)> {
        self.session(id)?.connection()
    }

    /// Every established connection.
    pub fn connections(&self) -> Vec<(SocketAddr, Arc<Secret>)> {
        self.players
            .values()
            .filter_map(|player| player.session.as_ref()?.connection())
            .collect()
    }

    /// How `receiver` hears `sender`, apart from permissions and distance.
    pub fn route(&self, sender: Uuid, receiver: Uuid) -> Option<Route> {
        if sender == receiver {
            return None;
        }
        let (sender, receiver) = (self.players.get(&sender)?, self.players.get(&receiver)?);
        if !sender.is_connected() || !receiver.is_connected() {
            return None;
        }
        if sender.speaks_in_channel_of(receiver) {
            return Some(Route::Direct);
        }
        if sender.is_private() {
            return None;
        }
        let (sender, receiver) = (&sender.state, &receiver.state);
        if sender.group.is_some() && sender.group == receiver.group {
            return Some(Route::Direct);
        }
        let leaves_group = self
            .group_type(sender)
            .is_none_or(|group_type| group_type == GroupType::Open);
        let enters_group = self.group_type(receiver) != Some(GroupType::Isolated);
        (leaves_group && enters_group).then_some(Route::Proximity)
    }

    fn group_type(&self, state: &PlayerState) -> Option<GroupType> {
        self.groups.get(&state.group?).map(|group| group.kind)
    }

    pub fn set_permissions(&mut self, id: Uuid, permissions: VoicePermissions) {
        if let Some(player) = self.players.get_mut(&id) {
            player.permissions = permissions;
        }
    }

    /// An unknown player has no permissions.
    pub fn permissions(&self, id: Uuid) -> VoicePermissions {
        self.players.get(&id).map_or(
            VoicePermissions {
                speak: false,
                listen: false,
            },
            |player| player.permissions,
        )
    }

    /// Whether to show a notice now, so that it does not repeat with every audio packet.
    pub fn notice_due(&mut self, id: Uuid, notice: Notice, now: Instant) -> bool {
        let Some(player) = self.players.get_mut(&id) else {
            return false;
        };
        let last = match notice {
            Notice::Speak => &mut player.speak_notice,
            Notice::Listen => &mut player.listen_notice,
        };
        if last.is_some_and(|last| now.saturating_duration_since(last) < NOTICE_INTERVAL) {
            return false;
        }
        *last = Some(now);
        true
    }
}

fn is_valid_password(password: &str) -> bool {
    !password.is_empty() && !password.chars().any(char::is_control)
}

fn is_valid_name(text: &str) -> bool {
    text.chars()
        .next()
        .is_some_and(|first| !first.is_whitespace())
        && !text.chars().any(char::is_control)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANNA: Uuid = Uuid::from_bytes([1; 16]);
    const BEN: Uuid = Uuid::from_bytes([2; 16]);
    const CARA: Uuid = Uuid::from_bytes([3; 16]);
    const KEY: [u8; 16] = [7; 16];

    fn empty() -> VoiceRegistry {
        VoiceRegistry::new(Duration::from_secs(1), 16.0)
    }

    fn address(port: u16) -> SocketAddr {
        SocketAddr::from(([127, 0, 0, 1], port))
    }

    fn connect(registry: &mut VoiceRegistry, id: Uuid, from: SocketAddr, now: Instant) {
        assert!(registry.start_session(id, Arc::new(Secret::from_bytes(KEY).unwrap())));
        assert!(registry.authenticate(id, (id, KEY), from));
        assert_eq!(
            registry.check_connection(id, from, now),
            Some(Check::Connected)
        );
    }

    /// Anna, Ben and Cara, all connected.
    fn connected() -> VoiceRegistry {
        let mut registry = empty();
        for (index, id) in [ANNA, BEN, CARA].into_iter().enumerate() {
            registry.add_player(id, index as i32, format!("player{index}"), Weak::new());
            connect(
                &mut registry,
                id,
                address(1000 + index as u16),
                Instant::now(),
            );
        }
        registry
    }

    fn group(kind: GroupType, password: Option<&str>) -> Group {
        Group {
            id: Uuid::new_v4(),
            name: "Miners".to_string(),
            password: password.map(str::to_string),
            kind,
        }
    }

    #[test]
    fn routes_follow_group_rules() {
        let mut registry = connected();
        assert_eq!(registry.route(ANNA, ANNA), None);
        assert_eq!(registry.route(ANNA, BEN), Some(Route::Proximity));

        // Anna and Ben share the group, Cara is outside. Columns: Anna to Cara, Cara to Anna.
        for (group_type, from_group, into_group) in [
            (GroupType::Normal, None, Some(Route::Proximity)),
            (
                GroupType::Open,
                Some(Route::Proximity),
                Some(Route::Proximity),
            ),
            (GroupType::Isolated, None, None),
        ] {
            let group = group(group_type, None);
            let id = group.id;
            registry.create_group(ANNA, group).unwrap();
            registry.join_group(BEN, id, None);

            assert_eq!(registry.route(ANNA, BEN), Some(Route::Direct));
            assert_eq!(registry.route(ANNA, CARA), from_group, "{group_type:?}");
            assert_eq!(registry.route(CARA, ANNA), into_group, "{group_type:?}");
        }

        assert!(registry.set_disabled(BEN, true));
        assert_eq!(registry.route(ANNA, BEN), None);
        assert!(registry.set_disabled(BEN, false));

        registry.add_player(BEN, 9, "Ben".to_string(), Weak::new());
        assert_eq!(registry.route(ANNA, BEN), None, "not connected");
    }

    #[test]
    fn late_cleanup_keeps_the_new_connection() {
        let mut registry = empty();
        registry.add_player(ANNA, 1, "Anna".to_string(), Weak::new());
        registry.add_player(ANNA, 2, "Anna".to_string(), Weak::new());
        connect(&mut registry, ANNA, address(1), Instant::now());

        assert_eq!(registry.remove_player(ANNA, 1), None);
        assert!(registry.is_connected_from(ANNA, address(1)));
        assert_eq!(registry.remove_player(ANNA, 2), Some(None));
        assert!(!registry.is_connected_from(ANNA, address(1)));
    }

    #[test]
    fn connected_session_ignores_other_addresses() {
        let mut registry = connected();
        let (home, elsewhere) = (address(1000), address(4000));

        registry.authenticate(ANNA, (ANNA, KEY), elsewhere);
        assert_eq!(
            registry.check_connection(ANNA, elsewhere, Instant::now()),
            None
        );
        assert!(registry.is_connected_from(ANNA, home));
        assert!(!registry.is_connected_from(ANNA, elsewhere));
        assert_eq!(
            registry.check_connection(ANNA, home, Instant::now()),
            Some(Check::AlreadyConnected)
        );
    }

    #[test]
    fn authentication_needs_matching_id_and_key() {
        let mut registry = empty();
        registry.add_player(ANNA, 1, "Anna".to_string(), Weak::new());
        registry.start_session(ANNA, Arc::new(Secret::from_bytes(KEY).unwrap()));

        assert!(!registry.authenticate(ANNA, (ANNA, [8; 16]), address(1)));
        assert!(!registry.authenticate(ANNA, (BEN, KEY), address(1)));
        assert_eq!(
            registry.check_connection(ANNA, address(1), Instant::now()),
            None
        );
    }

    #[test]
    fn silent_session_expires_and_can_restart() {
        let start = Instant::now();
        let mut registry = empty();
        registry.add_player(ANNA, 1, "Anna".to_string(), Weak::new());
        connect(&mut registry, ANNA, address(1), start);
        assert!(!registry.state(ANNA).unwrap().disconnected);

        assert!(
            registry
                .expire(start + Duration::from_millis(9_900))
                .is_empty()
        );
        registry.keep_alive(ANNA, address(2), start + Duration::from_secs(5));
        assert_eq!(registry.expire(start + Duration::from_secs(10)), [ANNA]);
        assert!(registry.state(ANNA).unwrap().disconnected);
        connect(&mut registry, ANNA, address(3), start);

        registry.keep_alive(ANNA, address(3), start + Duration::from_secs(5));
        assert!(registry.expire(start + Duration::from_secs(10)).is_empty());
    }

    #[test]
    fn empty_groups_disappear() {
        let mut registry = connected();
        let (first, second) = (group(GroupType::Normal, None), group(GroupType::Open, None));
        let (first_id, second_id) = (first.id, second.id);

        assert_eq!(registry.create_group(ANNA, first), Some(None));
        assert_eq!(
            registry.join_group(BEN, first_id, None),
            JoinGroup::Joined { removed: None }
        );
        assert_eq!(
            registry.create_group(ANNA, second),
            Some(None),
            "Ben is left"
        );
        assert_eq!(
            registry.join_group(BEN, second_id, None),
            JoinGroup::Joined {
                removed: Some(first_id)
            }
        );
        assert_eq!(registry.leave_group(ANNA), None);
        assert_eq!(registry.remove_player(BEN, 1), Some(Some(second_id)));
        assert_eq!(registry.groups().count(), 0);
        assert_eq!(
            registry.join_group(ANNA, first_id, None),
            JoinGroup::Unknown
        );
    }

    #[test]
    fn rejoining_leaves_the_old_group() {
        let mut registry = connected();
        let group = group(GroupType::Normal, None);
        let id = group.id;
        registry.create_group(ANNA, group);

        assert_eq!(
            registry.add_player(ANNA, 9, "Anna".to_string(), Weak::new()),
            Some(id)
        );
        assert_eq!(registry.groups().count(), 0);
    }

    #[test]
    fn wrong_password_changes_nothing() {
        let mut registry = connected();
        let own = group(GroupType::Normal, None);
        let own_id = own.id;
        let locked = group(GroupType::Normal, Some("diamonds"));
        let locked_id = locked.id;
        registry.create_group(ANNA, locked);
        registry.create_group(BEN, own);

        for password in [None, Some("dirt")] {
            assert_eq!(
                registry.join_group(BEN, locked_id, password),
                JoinGroup::WrongPassword
            );
        }
        assert_eq!(registry.state(BEN).unwrap().group, Some(own_id));
        assert_eq!(
            registry.join_group(BEN, locked_id, Some("diamonds")),
            JoinGroup::Joined {
                removed: Some(own_id)
            }
        );
        assert_eq!(
            registry.join_group(BEN, locked_id, None),
            JoinGroup::AlreadyMember
        );
    }

    #[test]
    fn invalid_group_text_is_refused() {
        let mut registry = connected();
        for (name, password) in [
            ("", None),
            (" Miners", None),
            ("Mi\nners", None),
            ("Miners", Some("")),
            ("Miners", Some("\u{7}")),
        ] {
            let mut group = group(GroupType::Normal, password);
            group.name = name.to_string();
            assert_eq!(registry.create_group(ANNA, group), None, "{name:?}");
        }
        assert_eq!(registry.state(ANNA).unwrap().group, None);

        let spaced = group(GroupType::Normal, Some(" diamonds "));
        assert_eq!(registry.create_group(ANNA, spaced), Some(None));
    }

    fn channel(name: &str) -> Channel {
        Channel {
            owner: "radio".to_owned(),
            name: name.to_owned(),
        }
    }

    const BOTH: ChannelRole = ChannelRole {
        speaks: true,
        listens: true,
        is_private: false,
        is_shared: false,
        shown_as: None,
    };

    #[test]
    fn channels_reach_only_those_who_listen_in_them() {
        let mut registry = connected();
        let isolated = group(GroupType::Isolated, None);
        registry.create_group(CARA, isolated).unwrap();
        assert_eq!(registry.route(ANNA, CARA), None);

        let speaks = ChannelRole {
            listens: false,
            ..BOTH
        };
        let listens = ChannelRole {
            speaks: false,
            ..BOTH
        };
        registry.join_channel(channel("news"), ANNA, speaks.clone());
        registry.join_channel(channel("news"), CARA, listens.clone());
        registry.join_channel(channel("other"), BEN, BOTH);
        assert_eq!(registry.route(ANNA, CARA), Some(Route::Direct));
        assert_eq!(registry.route(CARA, ANNA), None, "only listens");
        assert_eq!(registry.route(ANNA, BEN), Some(Route::Proximity));

        // The role changes instead of adding a second one.
        registry.join_channel(channel("news"), CARA, speaks);
        assert_eq!(registry.route(ANNA, CARA), None);
        assert_eq!(registry.channel_members(&channel("news")).len(), 2);

        registry.join_channel(channel("news"), CARA, listens);
        registry.set_disabled(CARA, true);
        assert_eq!(registry.route(ANNA, CARA), None, "turned off");
        registry.set_disabled(CARA, false);
        assert!(registry.leave_channel(&channel("news"), ANNA));
        assert!(!registry.leave_channel(&channel("news"), ANNA));
        assert_eq!(registry.route(ANNA, CARA), None);
    }

    #[test]
    fn private_channels_keep_out_the_group_and_those_nearby() {
        let mut registry = connected();
        let miners = group(GroupType::Normal, None);
        let id = miners.id;
        registry.create_group(ANNA, miners).unwrap();
        registry.join_group(BEN, id, None);
        let private = ChannelRole {
            is_private: true,
            ..BOTH
        };
        registry.join_channel(channel("call"), ANNA, private.clone());
        assert_eq!(registry.route(ANNA, BEN), None);
        assert_eq!(registry.route(ANNA, CARA), None);
        assert_eq!(registry.route(BEN, ANNA), Some(Route::Direct));

        registry.join_channel(channel("call"), CARA, private.clone());
        assert_eq!(registry.route(ANNA, CARA), Some(Route::Direct));

        let listens = ChannelRole {
            speaks: false,
            ..private
        };
        registry.join_channel(channel("call"), ANNA, listens);
        assert_eq!(registry.route(ANNA, BEN), Some(Route::Direct));
    }

    #[test]
    fn a_plugin_only_ends_its_own_channels_and_mutes() {
        let mut registry = connected();
        for id in [ANNA, BEN] {
            registry.join_channel(channel("call"), id, BOTH);
        }
        for plugin in ["radio", "radio", "guard"] {
            registry.set_muted(plugin, ANNA, true);
        }
        registry.set_muted("radio", ANNA, false);
        assert!(registry.is_muted(ANNA));

        registry.unmute_all("guard");
        for id in registry.players_with_channels("guard") {
            registry.leave_channels("guard", id);
        }
        assert!(!registry.is_muted(ANNA));
        assert_eq!(registry.route(ANNA, BEN), Some(Route::Direct));
        registry.unmute_all("radio");
        for id in registry.players_with_channels("radio") {
            registry.leave_channels("radio", id);
        }
        assert_eq!(registry.route(ANNA, BEN), Some(Route::Proximity));

        registry.set_muted("guard", ANNA, true);
        registry.add_player(ANNA, 9, "Anna".to_string(), Weak::new());
        assert!(!registry.is_muted(ANNA), "joined again");
    }

    fn changes(registry: &mut VoiceRegistry) -> Vec<(Uuid, VoiceChatChange)> {
        let changes = registry.take_changes().into_iter();
        changes.map(|change| (change.id, change.kind)).collect()
    }

    #[test]
    fn speech_ends_with_silence_or_when_the_player_cannot_speak() {
        use VoiceChatChange::{Disconnected, StartedSpeaking, StoppedSpeaking};

        let start = Instant::now();
        let mut registry = connected();
        changes(&mut registry);

        registry.speak(ANNA, start);
        registry.speak(ANNA, start + Duration::from_millis(400));
        registry.expire_speech(start + Duration::from_millis(899));
        assert!(registry.is_speaking(ANNA));
        assert_eq!(changes(&mut registry), [(ANNA, StartedSpeaking)]);
        registry.expire_speech(start + Duration::from_millis(900));
        assert!(!registry.is_anyone_speaking());
        assert_eq!(changes(&mut registry), [(ANNA, StoppedSpeaking)]);

        registry.speak(ANNA, start);
        registry.set_muted("guard", ANNA, true);
        registry.speak(BEN, start);
        registry.set_disabled(BEN, true);
        registry.speak(BEN, start);
        assert_eq!(
            changes(&mut registry),
            [
                (ANNA, StartedSpeaking),
                (ANNA, StoppedSpeaking),
                (BEN, StartedSpeaking),
                (BEN, StoppedSpeaking),
                (BEN, Disconnected),
            ]
        );
    }

    #[test]
    fn plugins_learn_once_who_can_take_part() {
        use VoiceChatChange::{Connected, Disconnected};

        let start = Instant::now();
        let mut registry = empty();
        registry.add_player(ANNA, 1, "Anna".to_string(), Weak::new());
        registry.set_disabled(ANNA, true);
        connect(&mut registry, ANNA, address(1), start);
        assert!(!registry.is_connected(ANNA), "turned off");
        assert_eq!(changes(&mut registry), []);

        registry.set_disabled(ANNA, false);
        assert!(registry.is_connected(ANNA));
        registry.expire(start + Duration::from_secs(10));
        assert_eq!(
            changes(&mut registry),
            [(ANNA, Connected), (ANNA, Disconnected)]
        );

        connect(&mut registry, ANNA, address(1), start);
        registry.add_player(ANNA, 2, "Anna".to_string(), Weak::new());
        registry.remove_player(ANNA, 1);
        registry.remove_player(ANNA, 2);
        assert_eq!(
            changes(&mut registry),
            [(ANNA, Connected), (ANNA, Disconnected)]
        );
    }

    #[test]
    fn notices_repeat_after_30_seconds() {
        let now = Instant::now();
        let mut registry = connected();
        assert!(registry.notice_due(ANNA, Notice::Speak, now));
        assert!(!registry.notice_due(ANNA, Notice::Speak, now + Duration::from_secs(29)));
        assert!(registry.notice_due(ANNA, Notice::Listen, now));
        assert!(registry.notice_due(ANNA, Notice::Speak, now + Duration::from_secs(30)));
    }

    #[test]
    fn players_without_the_mod_are_reported_once() {
        let limit = Duration::from_secs(10);
        let mut registry = empty();
        registry.add_player(ANNA, 1, "Anna".to_string(), Weak::new());
        registry.add_player(BEN, 2, "Ben".to_string(), Weak::new());
        registry.set_compatible(BEN);

        assert!(registry.take_overdue(limit, Instant::now()).is_empty());
        let later = Instant::now() + limit;
        assert_eq!(registry.take_overdue(limit, later), [ANNA]);
        assert!(registry.take_overdue(limit, later).is_empty());

        registry.add_player(ANNA, 3, "Anna".to_string(), Weak::new());
        assert_eq!(registry.take_overdue(limit, Instant::now() + limit), [ANNA]);
    }

    #[test]
    fn messages_are_limited_unless_turned_off() {
        let accepted = |rate| {
            let mut registry = VoiceRegistry::new(Duration::from_secs(1), rate);
            registry.add_player(ANNA, 1, "Anna".to_string(), Weak::new());
            (0..200).filter(|_| registry.allow_message(ANNA)).count()
        };
        assert!((80..90).contains(&accepted(16.0)));
        assert_eq!(accepted(-1.0), 200);
    }
}
