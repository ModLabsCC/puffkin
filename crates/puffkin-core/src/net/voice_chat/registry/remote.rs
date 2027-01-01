//! Members of shared channels who are on other servers, or were on one a moment ago.

use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

use puffkin_protocol::voice_chat::shared::{MemberChannel, SharedMember};
use uuid::Uuid;

/// Servers repeat what they say. After this long without a word, a server or a member is gone.
pub const SILENCE: Duration = Duration::from_secs(10);
/// How long somebody who left a server stays a member. They can be on their way to another one.
const WAY_LIMIT: Duration = Duration::from_secs(10);

struct Entry {
    server: u64,
    member: SharedMember,
    /// When the server last said this.
    at: Instant,
}

/// What servers say about their members. A player can be on two servers for a moment.
#[derive(Default)]
pub struct RemoteMembers {
    players: HashMap<Uuid, Vec<Entry>>,
    channels: HashMap<u64, HashSet<Uuid>>,
}

impl RemoteMembers {
    /// Takes what a server says about a player.
    pub fn update(&mut self, server: u64, mut member: SharedMember, now: Instant) {
        self.change(member.id, |entries| {
            if member.has_left {
                let has_left = |entry: &Entry| entry.server == server && entry.member.has_left;
                if entries.iter().any(has_left) {
                    return;
                }
                // Clients forget the sound of somebody without a connection.
                member.disconnected = true;
                member.is_speaking = false;
            } else {
                entries.retain(|entry| !entry.member.has_left);
            }
            entries.retain(|entry| entry.server != server);
            let is_needed = !member.has_left || entries.is_empty();
            if is_needed && !member.channels.is_empty() {
                entries.push(Entry {
                    server,
                    member,
                    at: now,
                });
            }
        });
    }

    /// Ends the time of somebody who left, because they arrived.
    pub fn arrived(&mut self, id: Uuid) {
        self.change(id, |entries| entries.retain(|entry| !entry.member.has_left));
    }

    /// Those about whom something is out of date.
    pub fn overdue(&self, now: Instant) -> Vec<Uuid> {
        let is_overdue = |entries: &[Entry]| entries.iter().any(|entry| is_overdue(entry, now));
        let players = self.players.iter();
        let players = players.filter(|(_, entries)| is_overdue(entries));
        players.map(|(id, _)| *id).collect()
    }

    pub fn remove_overdue(&mut self, id: Uuid, now: Instant) {
        self.change(id, |entries| {
            entries.retain(|entry| !is_overdue(entry, now));
        });
    }

    fn change(&mut self, id: Uuid, change: impl FnOnce(&mut Vec<Entry>)) {
        for channel in self.channels(id) {
            if let Some(members) = self.channels.get_mut(&channel.number) {
                members.remove(&id);
                if members.is_empty() {
                    self.channels.remove(&channel.number);
                }
            }
        }
        let entries = self.players.entry(id).or_default();
        change(entries);
        if entries.is_empty() {
            self.players.remove(&id);
        }
        for channel in self.channels(id) {
            let members = self.channels.entry(channel.number).or_default();
            members.insert(id);
        }
    }

    /// What the server on which a player arrived last says about them.
    pub fn get(&self, id: Uuid) -> Option<&SharedMember> {
        self.players.get(&id)?.last().map(|entry| &entry.member)
    }

    /// The channels of a player on all servers.
    pub fn channels(&self, id: Uuid) -> Vec<MemberChannel> {
        let entries = self.players.get(&id).into_iter().flatten();
        let channels = entries.flat_map(|entry| &entry.member.channels);
        channels.copied().collect()
    }

    pub fn members(&self, number: u64) -> impl Iterator<Item = Uuid> + '_ {
        self.channels.get(&number).into_iter().flatten().copied()
    }

    pub fn is_in(&self, id: Uuid, number: u64) -> bool {
        (self.channels.get(&number)).is_some_and(|members| members.contains(&id))
    }
}

fn is_overdue(entry: &Entry, now: Instant) -> bool {
    let limit = if entry.member.has_left {
        WAY_LIMIT
    } else {
        SILENCE
    };
    now.saturating_duration_since(entry.at) >= limit
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANNA: Uuid = Uuid::from_bytes([1; 16]);
    const TEAM: u64 = 7;

    fn anna(channels: &[u64], has_left: bool) -> SharedMember {
        let channel = |number: &u64| MemberChannel {
            number: *number,
            speaks: true,
            listens: true,
        };
        SharedMember {
            id: ANNA,
            name: "Anna".to_owned(),
            disabled: false,
            disconnected: false,
            is_speaking: !has_left,
            has_left,
            channels: channels.iter().map(channel).collect(),
        }
    }

    /// Whether Anna is a member after all of this, and whether she is connected.
    fn after(events: &[(u64, &[u64], bool)]) -> Option<bool> {
        let (mut members, now) = (RemoteMembers::default(), Instant::now());
        for (server, channels, has_left) in events {
            members.update(*server, anna(channels, *has_left), now);
        }
        let member = members.get(ANNA)?;
        members.is_in(ANNA, TEAM).then_some(!member.disconnected)
    }

    #[test]
    fn a_player_on_the_way_to_another_server_stays_a_member() {
        assert_eq!(after(&[(1, &[TEAM], false)]), Some(true));
        assert_eq!(
            after(&[(1, &[TEAM], false), (1, &[TEAM], true)]),
            Some(false)
        );
        let arrives_first = [
            (1, &[TEAM][..], false),
            (2, &[TEAM], false),
            (1, &[TEAM], true),
        ];
        assert_eq!(after(&arrives_first), Some(true));
        let leaves_first = [
            (1, &[TEAM][..], false),
            (1, &[TEAM], true),
            (2, &[TEAM], false),
        ];
        assert_eq!(after(&leaves_first), Some(true));
        let other_team = [
            (1, &[TEAM][..], false),
            (1, &[TEAM], true),
            (2, &[8], false),
        ];
        assert_eq!(after(&other_team), None);
        // A plugin took her out of the channel.
        assert_eq!(after(&[(1, &[TEAM], false), (1, &[], false)]), None);
    }

    #[test]
    fn members_end_without_news() {
        let (mut members, start) = (RemoteMembers::default(), Instant::now());
        let seconds = |seconds| start + Duration::from_secs(seconds);
        members.update(1, anna(&[TEAM], false), start);
        members.update(1, anna(&[TEAM], false), seconds(5));
        assert!(members.overdue(seconds(14)).is_empty());
        // That she left does not count anew each time.
        members.update(1, anna(&[TEAM], true), seconds(14));
        members.update(1, anna(&[TEAM], true), seconds(20));
        members.remove_overdue(ANNA, seconds(23));
        assert!(members.is_in(ANNA, TEAM));
        assert_eq!(members.overdue(seconds(24)), [ANNA]);
        members.remove_overdue(ANNA, seconds(24));
        assert!(members.get(ANNA).is_none());
        assert!(members.channels.is_empty());
    }
}
