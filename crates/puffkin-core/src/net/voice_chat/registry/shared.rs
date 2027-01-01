//! The channels that this server shares with others.

use std::{
    collections::{HashMap, HashSet},
    net::SocketAddr,
    sync::Arc,
    time::{Duration, Instant},
};

use puffkin_protocol::voice_chat::{
    datagram::Secret,
    shared::{MAX_CHANNELS, MemberChannel, NetworkSecret, SharedMember},
};
use tokio::sync::Notify;
use tracing::warn;
use uuid::Uuid;

use super::{Channel, ChannelRole, Membership, VoicePlayer, VoiceRegistry, remote::RemoteMembers};
use crate::net::voice_chat::ChannelMember;

/// Packets of a speaker can come in another order, but not by more than this.
const REORDERED_PACKETS: i64 = 100;
/// Without sound for this long, a speaker can be heard from another server.
const SWITCH_DELAY: Duration = Duration::from_millis(300);
/// Clients forget the last sequence number of a speaker after 30 seconds without sound.
const STREAM_LIMIT: Duration = Duration::from_secs(60);

pub struct Network {
    secret: Arc<NetworkSecret>,
    /// The number of this server.
    server: u64,
    /// Wakes the task that talks to the other servers.
    changed: Arc<Notify>,
    /// Players the other servers have to hear about.
    players: HashSet<Uuid>,
    left: Vec<SharedMember>,
    pub(super) remote: RemoteMembers,
}

impl VoicePlayer {
    fn is_in_network(&self) -> bool {
        self.channels.iter().any(|member| member.number.is_some())
    }

    const fn can_listen(&self) -> bool {
        self.is_connected() && self.permissions.listen
    }

    /// The numbers of the shared channels in which the player has a certain role.
    fn numbers(&self, has_role: fn(&ChannelRole) -> bool) -> impl Iterator<Item = u64> + '_ {
        let channels = self.channels.iter();
        channels.filter_map(move |member| member.number.filter(|_| has_role(&member.role)))
    }

    fn as_shared(&self, is_speaking: bool) -> SharedMember {
        let channels = self.channels.iter().filter_map(|member| {
            Some(MemberChannel {
                number: member.number?,
                speaks: member.role.speaks,
                listens: member.role.listens,
            })
        });
        SharedMember {
            id: self.state.id,
            name: self.state.name.clone(),
            disabled: self.state.disabled,
            disconnected: self.state.disconnected,
            is_speaking,
            has_left: false,
            channels: channels.collect(),
        }
    }
}

impl VoiceRegistry {
    /// Shares channels from now on.
    pub fn share(&mut self, secret: Arc<NetworkSecret>, server: u64, changed: Arc<Notify>) {
        self.network = Some(Network {
            secret,
            server,
            changed,
            players: HashSet::new(),
            left: Vec::new(),
            remote: RemoteMembers::default(),
        });
    }

    pub(super) fn remote(&self) -> Option<&RemoteMembers> {
        self.network.as_ref().map(|network| &network.remote)
    }

    /// What the other servers call a channel, if this one shares it.
    pub fn number(&self, channel: &Channel) -> Option<u64> {
        let secret = &self.network.as_ref()?.secret;
        Some(secret.channel_number(&channel.owner, &channel.name))
    }

    /// The number of a channel for a player who joins it.
    pub(super) fn shared_number(
        &self,
        channel: &Channel,
        id: Uuid,
        role: &ChannelRole,
    ) -> Option<u64> {
        let number = self.number(channel).filter(|_| role.is_shared)?;
        let player = self.players.get(&id)?;
        if player.numbers(|_| true).count() < MAX_CHANNELS {
            return Some(number);
        }
        warn!(
            "{} is in {MAX_CHANNELS} shared voice channels, so \"{}\" of {} only works on this server for them",
            player.state.name, channel.name, channel.owner
        );
        None
    }

    /// Lets the other servers know what is true for a player now.
    pub(super) fn tell_network(&mut self, id: Uuid) {
        if let Some(network) = &mut self.network
            && self
                .players
                .get(&id)
                .is_some_and(VoicePlayer::is_in_network)
        {
            network.players.insert(id);
            network.changed.notify_one();
        }
    }

    pub(super) fn left_channels(&mut self, id: Uuid, channels: &[Membership]) {
        if let Some(network) = &mut self.network
            && channels.iter().any(|member| member.number.is_some())
        {
            network.players.insert(id);
            network.changed.notify_one();
        }
    }

    pub(super) fn arrive_in_network(&mut self, id: Uuid) {
        self.tell_network(id);
        if let Some(network) = &mut self.network
            && self
                .players
                .get(&id)
                .is_some_and(VoicePlayer::is_in_network)
        {
            network.remote.arrived(id);
        }
    }

    /// Keeps a player who leaves this server in their shared channels for a moment. They can be on
    /// the way to another server.
    pub(super) fn leave_network(&mut self, id: Uuid) {
        if let Some(network) = &mut self.network
            && let Some(player) = self
                .players
                .get(&id)
                .filter(|player| player.is_in_network())
        {
            let mut member = player.as_shared(false);
            member.has_left = true;
            let server = network.server;
            network
                .remote
                .update(server, member.clone(), Instant::now());
            network.players.remove(&id);
            network.left.push(member);
            network.changed.notify_one();
        }
    }

    /// What the other servers do not know yet.
    pub fn take_network_changes(&mut self) -> Vec<SharedMember> {
        let Some(network) = &mut self.network else {
            return Vec::new();
        };
        let mut members = std::mem::take(&mut network.left);
        for id in std::mem::take(&mut network.players) {
            if let Some(player) = self.players.get(&id) {
                members.push(player.as_shared(self.speaking.contains_key(&id)));
            }
        }
        members
    }

    /// Every player of this server who is in a shared channel.
    pub fn shared_members(&self) -> Vec<SharedMember> {
        let players = self
            .players
            .iter()
            .filter(|(_, player)| player.is_in_network());
        players
            .map(|(id, player)| player.as_shared(self.speaking.contains_key(id)))
            .collect()
    }

    /// The shared channels in which somebody can listen here, in a fixed order.
    pub fn wanted_channels(&self) -> Vec<u64> {
        let listeners = self.players.values().filter(|player| player.can_listen());
        let mut wanted: Vec<_> = listeners
            .flat_map(|player| player.numbers(|role| role.listens))
            .collect();
        wanted.sort_unstable();
        wanted.dedup();
        wanted
    }

    /// The shared channels in which a player speaks.
    pub fn spoken_channels(&self, id: Uuid) -> Vec<u64> {
        let player = self.players.get(&id);
        player.map_or_else(Vec::new, |player| {
            player.numbers(|role| role.speaks).collect()
        })
    }

    /// The connections of those who hear a player of another server.
    pub fn listeners(&self, channels: &[u64]) -> Vec<(SocketAddr, Arc<Secret>)> {
        let listens = |player: &&VoicePlayer| {
            let mut heard = player.numbers(|role| role.listens);
            player.can_listen() && heard.any(|number| channels.contains(&number))
        };
        let players = self.players.values().filter(listens);
        players
            .filter_map(|player| player.session.as_ref()?.connection())
            .collect()
    }

    /// Takes what another server says about a player. Returns the channels for which that changed
    /// something that clients see.
    pub fn update_remote(&mut self, server: u64, member: SharedMember, now: Instant) -> Vec<u64> {
        let id = member.id;
        self.change_remote(id, |remote| remote.update(server, member, now))
    }

    /// Removes those without news, and returns them with their channels.
    pub fn expire_remote(&mut self, now: Instant) -> Vec<(Uuid, Vec<u64>)> {
        let overdue = self.remote().map(|remote| remote.overdue(now));
        let remove = |id| {
            let channels = self.change_remote(id, |remote| remote.remove_overdue(id, now));
            (id, channels)
        };
        overdue.into_iter().flatten().map(remove).collect()
    }

    fn change_remote(&mut self, id: Uuid, change: impl FnOnce(&mut RemoteMembers)) -> Vec<u64> {
        let Some(network) = &mut self.network else {
            return Vec::new();
        };
        let seen = |remote: &RemoteMembers| {
            let member = remote.get(id);
            let state = member.map(|member| (member.disabled, member.disconnected));
            let mut numbers: Vec<_> = (remote.channels(id).iter())
                .map(|channel| channel.number)
                .collect();
            numbers.sort_unstable();
            (state, numbers)
        };
        let before = seen(&network.remote);
        change(&mut network.remote);
        let after = seen(&network.remote);
        if before == after {
            return Vec::new();
        }
        let mut numbers = [before.1, after.1].concat();
        numbers.sort_unstable();
        numbers.dedup();
        numbers
    }

    /// Everyone in a channel. With `is_shared`, that includes those on other servers.
    pub fn all_channel_members(&self, channel: &Channel, is_shared: bool) -> Vec<ChannelMember> {
        let mut members = Vec::new();
        for (id, player) in &self.players {
            let mut channels = player.channels.iter();
            if let Some(member) = channels.find(|member| member.channel == *channel) {
                members.push(ChannelMember {
                    id: *id,
                    name: player.state.name.clone(),
                    speaks: member.role.speaks,
                    listens: member.role.listens,
                    is_speaking: self.speaking.contains_key(id),
                    player: player.player.upgrade(),
                });
            }
        }
        let number = self.number(channel).filter(|_| is_shared);
        let Some((number, remote)) = number.zip(self.remote()) else {
            return members;
        };
        for id in remote.members(number) {
            let here = self.players.get(&id);
            let channels = remote.channels(id);
            let role = channels.iter().rfind(|channel| channel.number == number);
            if let (Some(member), Some(role)) = (remote.get(id), role)
                && !here.is_some_and(|player| player.is_in(channel))
            {
                members.push(ChannelMember {
                    id,
                    name: member.name.clone(),
                    speaks: role.speaks,
                    listens: role.listens,
                    is_speaking: member.is_speaking,
                    player: here.and_then(|player| player.player.upgrade()),
                });
            }
        }
        members
    }

    pub fn has_player(&self, id: Uuid) -> bool {
        self.players.contains_key(&id)
    }

    /// The number under which clients get a sound of a player, or `None` if they are heard from
    /// another server. `server` is `None` for the players of this one.
    pub fn sequence(
        &mut self,
        speaker: Uuid,
        server: Option<u64>,
        sequence: i64,
        now: Instant,
    ) -> Option<i64> {
        self.streams.sequence(speaker, server, sequence, now)
    }
}

/// The last sound of a player. Clients only play what has a higher number than that, and their mod
/// begins at zero again on each server.
struct Stream {
    server: Option<u64>,
    offset: i64,
    last: i64,
    heard: Instant,
}

#[derive(Default)]
pub struct Streams(HashMap<Uuid, Stream>);

impl Streams {
    fn sequence(
        &mut self,
        speaker: Uuid,
        server: Option<u64>,
        sequence: i64,
        now: Instant,
    ) -> Option<i64> {
        let stream = self.0.entry(speaker).or_insert(Stream {
            server,
            offset: 0,
            last: sequence,
            heard: now,
        });
        let switches = stream.server != server;
        if switches
            && server.is_some()
            && now.saturating_duration_since(stream.heard) < SWITCH_DELAY
        {
            return None;
        }
        let first = stream.last.saturating_sub(REORDERED_PACKETS);
        if switches || sequence.saturating_add(stream.offset) < first {
            stream.offset = stream.last.saturating_add(1).saturating_sub(sequence);
            stream.server = server;
        }
        let sequence = sequence.saturating_add(stream.offset);
        stream.last = stream.last.max(sequence);
        stream.heard = now;
        Some(sequence)
    }

    pub(super) fn expire(&mut self, now: Instant) {
        self.0
            .retain(|_, stream| now.saturating_duration_since(stream.heard) < STREAM_LIMIT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_speaker_goes_on_after_a_change_of_the_server() {
        const ANNA: Uuid = Uuid::from_bytes([1; 16]);
        let (mut streams, start) = (Streams::default(), Instant::now());
        let mut at = |milliseconds, server, sequence| {
            let now = start + Duration::from_millis(milliseconds);
            streams.sequence(ANNA, server, sequence, now)
        };
        assert_eq!(at(0, None, 500), Some(500));
        assert_eq!(at(20, None, 502), Some(502));
        assert_eq!(at(40, None, 501), Some(501));
        // The old server still has sound of her, so the new one is not heard yet.
        assert_eq!(at(60, Some(1), 0), None);
        assert_eq!(at(400, Some(1), 3), Some(503));
        assert_eq!(at(420, Some(1), 4), Some(504));
        assert_eq!(at(440, Some(2), 9), None);
        // Players of this server always come first.
        assert_eq!(at(440, None, 0), Some(505));
        // Her mod connected again and begins anew.
        assert_eq!(at(460, None, 1000), Some(1505));
        assert_eq!(at(480, None, 0), Some(1506));
        assert_eq!(at(500, None, i64::MAX), Some(i64::MAX));
        assert!(at(520, None, i64::MIN).is_some());
    }
}
