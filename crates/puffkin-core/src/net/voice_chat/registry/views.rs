//! What the client of a player knows about the others.
//!
//! Every client gets its own answer. The mod only knows groups, so a channel that it shows is the
//! group of everyone in it, but only for those who see the channel.

use std::collections::{HashMap, HashSet};

use puffkin_protocol::voice_chat::channel::PlayerState;
use uuid::Uuid;

use super::{Channel, Membership, VoicePlayer, VoiceRegistry};

/// The mod reads at most this many characters.
const MAX_NAME_LENGTH: usize = 512;

/// A channel that the mod shows as the group of a player.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShownChannel {
    pub id: Uuid,
    pub name: String,
}

/// What depends on the channels of a player.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct View {
    pub shown: Option<ShownChannel>,
    /// The group of the mod or the shown channel.
    pub group: Option<Uuid>,
    /// Those who are in the shown channel, or in a shared one on another server.
    pub players: HashMap<Uuid, PlayerState>,
}

/// The group that stands for a channel. It is the same for everyone.
fn group_id(channel: &Channel) -> Uuid {
    let name = [channel.owner.as_str(), channel.name.as_str()].join("\0");
    Uuid::new_v3(&Uuid::NAMESPACE_OID, name.as_bytes())
}

impl VoicePlayer {
    /// The channel that the mod shows. A group that the player chose themselves comes first, and
    /// then the last channel they got into.
    fn shown_channel(&self) -> Option<(&Membership, &str)> {
        if self.state.group.is_some() {
            return None;
        }
        let mut channels = self.channels.iter().rev();
        channels.find_map(|member| Some((member, member.role.shown_as.as_deref()?)))
    }
}

impl VoiceRegistry {
    fn is_member(&self, id: Uuid, membership: &Membership) -> bool {
        let player = self.players.get(&id);
        player.is_some_and(|player| player.is_in(&membership.channel))
            || membership
                .number
                .is_some_and(|number| self.remote().is_some_and(|remote| remote.is_in(id, number)))
    }

    /// Whether a player of another server is in a channel of this player.
    fn meets(&self, player: &VoicePlayer, remote: Uuid) -> bool {
        let Some(members) = self.remote() else {
            return false;
        };
        let mut numbers = player.channels.iter().filter_map(|member| member.number);
        numbers.any(|number| members.is_in(remote, number))
    }

    /// What the client of a player has to know about another one or themselves, if anything.
    pub fn state_for(&self, viewer: Uuid, id: Uuid) -> Option<PlayerState> {
        let viewer = self.players.get(&viewer)?;
        let shown = viewer
            .shown_channel()
            .filter(|(membership, _)| self.is_member(id, membership))
            .map(|(membership, _)| group_id(&membership.channel));
        if let Some(player) = self.players.get(&id) {
            let mut state = player.state.clone();
            state.group = shown.or(state.group);
            return Some(state);
        }
        let member = self.remote()?.get(id)?;
        self.meets(viewer, id).then(|| PlayerState {
            id,
            name: member.name.clone(),
            disabled: member.disabled,
            disconnected: member.disconnected,
            group: shown,
        })
    }

    pub fn view(&self, viewer: Uuid) -> View {
        let Some(player) = self.players.get(&viewer) else {
            return View::default();
        };
        let shown = player.shown_channel();
        let mut ids = HashSet::new();
        if let Some((membership, _)) = shown {
            let players = self.players.iter();
            let members = players.filter(|(_, player)| player.is_in(&membership.channel));
            ids.extend(members.map(|(id, _)| *id));
        }
        for membership in &player.channels {
            if let (Some(number), Some(remote)) = (membership.number, self.remote()) {
                ids.extend(remote.members(number));
            }
        }
        let shown = shown.map(|(membership, name)| ShownChannel {
            id: group_id(&membership.channel),
            name: name[..name.floor_char_boundary(MAX_NAME_LENGTH)].to_owned(),
        });
        let states = ids.into_iter();
        View {
            group: (shown.as_ref().map(|shown| shown.id)).or(player.state.group),
            shown,
            players: states
                .filter_map(|id| Some((id, self.state_for(viewer, id)?)))
                .collect(),
        }
    }

    /// Those to whom the mod shows a channel.
    pub fn viewers(&self, channel: &Channel) -> Vec<Uuid> {
        let sees = |player: &VoicePlayer| {
            (player.shown_channel()).is_some_and(|(membership, _)| membership.channel == *channel)
        };
        let players = self.players.iter().filter(|(_, player)| sees(player));
        players.map(|(id, _)| *id).collect()
    }

    /// Those who are in one of these shared channels.
    pub fn players_in(&self, numbers: &[u64]) -> Vec<Uuid> {
        let is_in = |player: &VoicePlayer| {
            let mut channels = player.channels.iter().filter_map(|member| member.number);
            channels.any(|number| numbers.contains(&number))
        };
        let players = self.players.iter().filter(|(_, player)| is_in(player));
        players.map(|(id, _)| *id).collect()
    }
}

impl View {
    /// Those whose state is another one in the other view.
    pub fn differences(&self, other: &Self) -> Vec<Uuid> {
        let ids = self.players.keys().chain(other.players.keys());
        let mut ids: Vec<_> = ids
            .filter(|id| self.players.get(*id) != other.players.get(*id))
            .copied()
            .collect();
        ids.sort_unstable();
        ids.dedup();
        ids
    }
}
