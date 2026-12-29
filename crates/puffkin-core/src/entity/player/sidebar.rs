//! Lines on the right of the screen that a plugin shows besides the scoreboard.

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, PoisonError, Weak},
};

use bytes::Bytes;
use puffkin_data::scoreboard::ScoreboardDisplaySlot;
use puffkin_protocol::{
    NumberFormat,
    bedrock::client::{
        remove_objective::CRemoveObjective as BRemoveObjective,
        set_display_objective::CSetDisplayObjective as BSetDisplayObjective,
        set_score::{CSetScore as BSetScore, ScoreEntry},
    },
    codec::var_int::VarInt,
    java::client::play::{
        CDisplayObjective, CResetScore, CSetPlayerTeam, CUpdateObjectives, CUpdateScore, Mode,
        RenderType, TeamMethod, TeamParameters,
    },
};
use puffkin_util::{text::TextComponent, translation::Locale};

use super::{CustomScoreboard, Player};
use crate::{
    net::{ClientPlatform, java::JavaClient},
    world::scoreboard::{
        BedrockDisplaySlot, BedrockObjectivePacket, CollisionRule, NameTagVisibility,
        bedrock_score_batches,
    },
};

/// Clients before 1.18 know no longer names.
const OBJECTIVE: &str = "puffkin.sidebar";

/// The type of a Bedrock score that has a text instead of an entity.
const FAKE_PLAYER: i32 = 3;

/// As many as the clients show.
pub const MAX_LINES: usize = 15;

type Text = Arc<TextComponent>;

/// A title and lines for any number of players. Each of them can have lines of their own.
pub struct Sidebar(Mutex<State>);

struct State {
    title: Text,
    lines: Vec<Text>,
    viewers: Vec<Viewer>,
}

struct Viewer {
    player: Weak<Player>,
    own_lines: BTreeMap<usize, Text>,
}

/// The sidebars that a player has at the moment.
#[derive(Default)]
pub struct PlayerSidebars {
    /// Only the last one is visible.
    open: Vec<Arc<Sidebar>>,
    /// Whether the client has got its scoreboard, so that it knows what a sidebar is.
    is_ready: bool,
    sent: Option<Content>,
}

/// What a client shows.
#[derive(Clone, PartialEq, Eq)]
struct Content {
    title: Text,
    lines: Vec<Text>,
}

impl Sidebar {
    #[must_use]
    pub fn new(title: TextComponent) -> Arc<Self> {
        Arc::new(Self(Mutex::new(State {
            title: Arc::new(title),
            lines: Vec::new(),
            viewers: Vec::new(),
        })))
    }

    pub fn set_title(&self, title: TextComponent) {
        self.change(|state| state.title = Arc::new(title));
    }

    /// Changes all lines, the first one is on top. Lines after [`MAX_LINES`] are left out.
    pub fn set_lines(&self, lines: Vec<TextComponent>) {
        let lines = lines.into_iter().take(MAX_LINES).map(Arc::new).collect();
        self.change(|state| state.lines = lines);
    }

    /// Changes one line. Those between it and the last one so far are empty.
    pub fn set_line(&self, index: usize, line: TextComponent) {
        if index >= MAX_LINES {
            return;
        }
        self.change(|state| {
            if state.lines.len() <= index {
                let empty = Arc::new(TextComponent::empty());
                state.lines.resize(index + 1, empty);
            }
            state.lines[index] = Arc::new(line);
        });
    }

    /// Changes the first lines for one player, who sees these instead of those for everyone.
    pub fn set_lines_for(&self, player: &Arc<Player>, lines: Vec<TextComponent>) {
        let lines = lines.into_iter().take(MAX_LINES).map(Arc::new);
        self.lock().viewer(player).own_lines = lines.enumerate().collect();
        player.update_sidebar();
    }

    /// Changes one line for one player. Without a line they see the one for everyone again.
    pub fn set_line_for(&self, player: &Arc<Player>, index: usize, line: Option<TextComponent>) {
        {
            let mut state = self.lock();
            let own_lines = &mut state.viewer(player).own_lines;
            match line {
                Some(line) if index < MAX_LINES => {
                    own_lines.insert(index, Arc::new(line));
                }
                _ => {
                    own_lines.remove(&index);
                }
            }
        }
        player.update_sidebar();
    }

    /// Takes it away from everyone who sees it.
    pub fn hide_from_all(self: &Arc<Self>) {
        let players = self.lock().players();
        for player in players {
            player.hide_sidebar(self);
        }
    }

    fn change(&self, change: impl FnOnce(&mut State)) {
        let players = {
            let mut state = self.lock();
            change(&mut state);
            state.players()
        };
        // They read the newest lines, whichever of two changes comes last
        for player in players {
            player.update_sidebar();
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl State {
    fn viewer(&mut self, player: &Arc<Player>) -> &mut Viewer {
        let player = Arc::downgrade(player);
        let known = (self.viewers.iter()).position(|viewer| viewer.player.ptr_eq(&player));
        let index = known.unwrap_or_else(|| {
            self.viewers.retain(|viewer| viewer.player().is_some());
            self.viewers.push(Viewer {
                player,
                own_lines: BTreeMap::new(),
            });
            self.viewers.len() - 1
        });
        &mut self.viewers[index]
    }

    fn players(&self) -> Vec<Arc<Player>> {
        self.viewers.iter().filter_map(Viewer::player).collect()
    }

    fn content_for(&self, player: &Player) -> Content {
        let mut lines = self.lines.clone();
        let viewer =
            (self.viewers.iter()).find(|viewer| std::ptr::eq(viewer.player.as_ptr(), player));
        for (index, line) in viewer.iter().flat_map(|viewer| &viewer.own_lines) {
            if lines.len() <= *index {
                lines.resize(index + 1, Arc::new(TextComponent::empty()));
            }
            lines[*index] = line.clone();
        }
        Content {
            title: self.title.clone(),
            lines,
        }
    }
}

impl Viewer {
    /// The player, unless they have left.
    fn player(&self) -> Option<Arc<Player>> {
        (self.player.upgrade()).filter(|player| !player.client.closed())
    }
}

impl Player {
    /// Shows a sidebar over those that the player has already, and over that of the scoreboard.
    pub fn show_sidebar(self: &Arc<Self>, sidebar: &Arc<Sidebar>) {
        sidebar.lock().viewer(self);
        let mut sidebars = self.lock_sidebars();
        sidebars.open.retain(|open| !Arc::ptr_eq(open, sidebar));
        sidebars.open.push(sidebar.clone());
        sidebars.update(self);
    }

    /// Shows the sidebar before this one again, or that of the scoreboard.
    pub fn hide_sidebar(&self, sidebar: &Arc<Sidebar>) {
        // Whoever changes a scoreboard holds it while they look at the sidebars
        let world = self.world();
        let shared = (world.scoreboard.lock()).unwrap_or_else(PoisonError::into_inner);
        let custom = (self.custom_scoreboard.lock()).unwrap_or_else(PoisonError::into_inner);
        let mut sidebars = self.lock_sidebars();
        let had_one = sidebars.sent.is_some();
        sidebars.open.retain(|open| !Arc::ptr_eq(open, sidebar));
        sidebars.update(self);
        if had_one && sidebars.sent.is_none() {
            match (self.client.as_ref(), custom.as_ref()) {
                (ClientPlatform::Java(_), Some(CustomScoreboard::Java(board))) => {
                    board.show_sidebar_to(self);
                }
                (ClientPlatform::Bedrock(_), Some(CustomScoreboard::Bedrock(board))) => {
                    board.show_sidebar_to(self);
                }
                _ => shared.show_sidebar_to(self),
            }
        }
    }

    fn update_sidebar(&self) {
        self.lock_sidebars().update(self);
    }

    /// Shows the sidebar to a client that just got its scoreboard.
    pub(crate) fn start_sidebar(&self) {
        self.lock_sidebars().is_ready = true;
        self.keep_sidebar();
    }

    /// Shows the sidebar again after a scoreboard has shown another one.
    pub(crate) fn keep_sidebar(&self) {
        let mut sidebars = self.lock_sidebars();
        if sidebars.sent.is_some() {
            if let Some(client) = self.client.bedrock() {
                // It only knows an objective while that is on the screen
                bedrock_removal().send(client);
                sidebars.sent = None;
            } else {
                self.try_send_client_packet(&java_display());
            }
        }
        sidebars.update(self);
    }

    /// Encoded packets that remove the sidebar from a Java client.
    pub(crate) fn java_sidebar_removal(&self) -> Vec<Bytes> {
        java_changes(self.lock_sidebars().sent.as_ref(), None)
    }

    fn lock_sidebars(&self) -> std::sync::MutexGuard<'_, PlayerSidebars> {
        (self.sidebars.lock()).unwrap_or_else(PoisonError::into_inner)
    }
}

impl PlayerSidebars {
    /// Sends what the client does not show yet.
    fn update(&mut self, player: &Player) {
        if !self.is_ready {
            return;
        }
        let content = (self.open.last()).map(|sidebar| sidebar.lock().content_for(player));
        match player.client.as_ref() {
            ClientPlatform::Java(client) => {
                for packet in java_changes(self.sent.as_ref(), content.as_ref()) {
                    client.try_enqueue_packet(packet);
                }
            }
            ClientPlatform::Bedrock(client) => {
                let locale = player.locale();
                for packet in bedrock_changes(self.sent.as_ref(), content.as_ref(), locale) {
                    packet.send(client);
                }
            }
            ClientPlatform::SimulatedPlayer(_) => {}
        }
        self.sent = content;
    }
}

/// The line at an index before and after a change, for all lines that are different.
fn changed_lines<'a>(
    before: Option<&'a Content>,
    after: Option<&'a Content>,
) -> impl Iterator<Item = (usize, Option<&'a Text>, Option<&'a Text>)> {
    (0..MAX_LINES)
        .map(move |index| {
            let line = |content: Option<&'a Content>| content?.lines.get(index);
            (index, line(before), line(after))
        })
        .filter(|(_, before, after)| before != after)
}

fn java_display() -> CDisplayObjective {
    CDisplayObjective::new(ScoreboardDisplaySlot::Sidebar, OBJECTIVE.to_owned())
}

/// Each line is the prefix of a team, which all versions show and change in place. Its only
/// member is a color code, so that nothing else is on the line.
fn java_changes(before: Option<&Content>, after: Option<&Content>) -> Vec<Bytes> {
    let mut packets = Vec::new();
    let empty = TextComponent::empty();
    let objective = |mode, title: &TextComponent| {
        JavaClient::encode_packet(&CUpdateObjectives::new(
            OBJECTIVE.to_owned(),
            mode,
            title.clone(),
            RenderType::Integer,
            Some(NumberFormat::Blank),
        ))
    };
    match (before, after) {
        (None, Some(after)) => packets.extend(objective(Mode::Add, &after.title)),
        (Some(before), Some(after)) if before.title != after.title => {
            packets.extend(objective(Mode::Update, &after.title));
        }
        _ => {}
    }

    for (index, before, line) in changed_lines(before, after) {
        let holder = format!("§{index:x}");
        let method = match (before, line) {
            (None, _) => TeamMethod::Create,
            (Some(_), Some(_)) => TeamMethod::Update,
            (Some(_), None) => TeamMethod::Remove,
        };
        packets.extend(JavaClient::encode_packet(&CSetPlayerTeam {
            team_name: format!("puffkin.line.{index}"),
            method,
            parameters: line.map(|line| TeamParameters {
                display_name: &empty,
                options: 0,
                nametag_visibility: NameTagVisibility::Always.to_str(),
                collision_rule: CollisionRule::Always.to_str(),
                color: -1,
                player_prefix: line,
                player_suffix: &empty,
            }),
            players: if before.is_none() {
                Box::new([holder.clone()])
            } else {
                Box::new([])
            },
        }));
        if before.is_none() {
            // The highest one is on top, and an old client shows it
            let score = VarInt((MAX_LINES - index) as i32);
            let objective = OBJECTIVE.to_owned();
            let score = CUpdateScore::new(holder, objective, score, None, None);
            packets.extend(JavaClient::encode_packet(&score));
        } else if line.is_none() && after.is_some() {
            let reset = CResetScore::new(holder, Some(OBJECTIVE.to_owned()));
            packets.extend(JavaClient::encode_packet(&reset));
        }
    }

    match (before, after) {
        (None, Some(_)) => packets.extend(JavaClient::encode_packet(&java_display())),
        (Some(_), None) => packets.extend(objective(Mode::Remove, &empty)),
        _ => {}
    }
    packets
}

fn bedrock_removal() -> BedrockObjectivePacket {
    BedrockObjectivePacket::Remove(BRemoveObjective {
        objective_name: OBJECTIVE.to_owned(),
    })
}

fn bedrock_changes(
    mut before: Option<&Content>,
    after: Option<&Content>,
    locale: Locale,
) -> Vec<BedrockObjectivePacket> {
    let mut packets = Vec::new();
    // The title of an objective can not be changed
    if before.is_some() && before.map(|before| &before.title) != after.map(|after| &after.title) {
        packets.push(bedrock_removal());
        before = None;
    }
    let Some(content) = after else {
        return packets;
    };
    if before.is_none() {
        packets.push(BedrockObjectivePacket::Display(BSetDisplayObjective {
            display_slot_name: BedrockDisplaySlot::Sidebar.to_str().to_owned(),
            objective_name: OBJECTIVE.to_owned(),
            objective_display_name: content.title.0.to_bedrock_legacy(locale),
            criteria_name: "dummy".to_owned(),
            sort_order: VarInt(0),
        }));
    }

    let entry = |index: usize, text: String| {
        let place = index as i32 + 1;
        ScoreEntry {
            scoreboard_id: place.into(),
            objective_name: OBJECTIVE.to_owned(),
            score: VarInt(place),
            entry_type: VarInt(FAKE_PLAYER),
            entity_unique_id: 0,
            custom_name: text,
        }
    };
    let (mut old, mut new) = (Vec::new(), Vec::new());
    for (index, before, line) in changed_lines(before, after) {
        if before.is_some() {
            old.push(entry(index, String::new()));
        }
        if let Some(line) = line {
            // Two names that are the same would be one line
            let text = line.0.to_bedrock_legacy(locale);
            new.push(entry(index, format!("{text}§{index:x}")));
        }
    }
    if !old.is_empty() {
        packets.push(BedrockObjectivePacket::Scores(BSetScore {
            action: VarInt(1),
            entries: old,
        }));
    }
    packets.extend(bedrock_score_batches(new.into_iter()).map(BedrockObjectivePacket::Scores));
    packets
}

#[cfg(test)]
mod tests {
    use super::*;

    fn content(title: &str, lines: &[&str]) -> Content {
        let text = |text: &str| Arc::new(TextComponent::text(text.to_owned()));
        Content {
            title: text(title),
            lines: lines.iter().map(|line| text(line)).collect(),
        }
    }

    /// `+` and `-` for each line that is sent, `[title]` and `x` for the objective.
    fn sent(before: Option<&Content>, after: Option<&Content>) -> Vec<String> {
        let mut sent = Vec::new();
        for packet in bedrock_changes(before, after, Locale::EnUs) {
            match packet {
                BedrockObjectivePacket::Remove(_) => sent.push("x".to_owned()),
                BedrockObjectivePacket::Display(packet) => {
                    sent.push(format!("[{}]", packet.objective_display_name));
                }
                BedrockObjectivePacket::Scores(packet) => {
                    let sign = if packet.action.0 == 0 { '+' } else { '-' };
                    let lines = packet.entries.iter();
                    sent.extend(lines.map(|line| {
                        let (id, score) = (line.scoreboard_id, line.score.0);
                        format!("{sign}{id}:{score}:{}", line.custom_name)
                    }));
                }
            }
        }
        sent
    }

    #[test]
    fn bedrock_only_gets_the_lines_that_change() {
        let first = content("Sky", &["a", "", ""]);
        let all = ["[Sky]", "+1:1:a§0", "+2:2:§1", "+3:3:§2"];
        assert_eq!(sent(None, Some(&first)), all);
        assert!(sent(Some(&first), Some(&first.clone())).is_empty());

        let second = content("Sky", &["a", "b"]);
        assert_eq!(
            sent(Some(&first), Some(&second)),
            ["-2:2:", "-3:3:", "+2:2:b§1"]
        );

        let third = content("New", &["a"]);
        assert_eq!(
            sent(Some(&second), Some(&third)),
            ["x", "[New]", "+1:1:a§0"]
        );
        assert_eq!(sent(Some(&third), None), ["x"]);
    }
}
