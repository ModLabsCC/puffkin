//! Reads and writes `scoreboard.dat`, like vanilla's `ScoreboardSaveData`.
//!
//! Vanilla leaves out every value that equals its default, and so does this.

use std::path::Path;

use pumpkin_data::packet::CURRENT_MC_VERSION;
use pumpkin_nbt::{compound::NbtCompound, tag::NbtTag};
use pumpkin_protocol::{NumberFormat, codec::var_int::VarInt, java::client::play::RenderType};
use pumpkin_util::text::{TextComponent, color::NamedColor, style::Style};
use pumpkin_world::world_info::{
    WorldInfoError,
    data_files::{read_or_set_aside, write_saved_data},
};
use rustc_hash::{FxHashMap, FxHashSet};
use tracing::warn;

use super::{
    CollisionRule, DISPLAY_SLOTS, NameTagVisibility, Scoreboard, ScoreboardObjective,
    ScoreboardScore, Team,
};

const SAVE_FILE: &str = "scoreboard.dat";

const DEFAULT_CRITERION: &str = "dummy";

impl Scoreboard {
    pub(crate) fn load(level_folder: &Path) -> Self {
        read_or_set_aside(level_folder, SAVE_FILE)
            .map(|data| Self::from_nbt(&data))
            .unwrap_or_default()
    }

    pub(crate) fn save(&self, level_folder: &Path) -> Result<(), WorldInfoError> {
        write_saved_data(level_folder, SAVE_FILE, self.to_nbt())
    }

    fn from_nbt(data: &NbtCompound) -> Self {
        let mut scoreboard = Self::default();
        for objective in read_entries(data, "Objectives", read_objective) {
            scoreboard
                .objectives
                .insert(objective.name.clone(), objective);
        }
        for score in read_entries(data, "PlayerScores", read_score) {
            if !scoreboard.objectives.contains_key(&score.objective_name) {
                warn!(
                    "Skipping a score in {SAVE_FILE} for the unknown objective {}",
                    score.objective_name
                );
                continue;
            }
            scoreboard
                .scores
                .entry(score.objective_name.clone())
                .or_default()
                .insert(score.entity_name.clone(), score);
        }
        if let Some(slots) = data.get_compound("DisplaySlots") {
            for &(name, slot) in DISPLAY_SLOTS {
                if let Some(objective) = slots.get_string(name)
                    && scoreboard.objectives.contains_key(objective)
                {
                    scoreboard.display_slots.insert(slot, objective.to_owned());
                }
            }
        }
        // An entity is in one team at most. Vanilla joins them in order, so the last one keeps it.
        let mut members = FxHashSet::default();
        for mut team in read_entries(data, "Teams", read_team).into_iter().rev() {
            team.players.retain(|player| members.insert(player.clone()));
            scoreboard.teams.insert(team.name.clone(), team);
        }
        scoreboard
    }

    fn to_nbt(&self) -> NbtCompound {
        let mut data = NbtCompound::new();
        for (key, entries) in [
            (
                "Objectives",
                write_entries(self.objectives.values(), write_objective),
            ),
            (
                "PlayerScores",
                write_entries(
                    self.scores.values().flat_map(FxHashMap::values),
                    write_score,
                ),
            ),
            ("Teams", write_entries(self.teams.values(), write_team)),
        ] {
            if !entries.is_empty() {
                data.put_list(key, entries);
            }
        }

        let mut slots = NbtCompound::new();
        for &(name, slot) in DISPLAY_SLOTS {
            if let Some(objective) = self.display_slots.get(&slot) {
                slots.put_string(name, objective.clone());
            }
        }
        if !slots.is_empty() {
            data.put_compound("DisplaySlots", slots);
        }
        data
    }
}

/// Reads the entries of a list, leaving out those that are invalid.
fn read_entries<T>(
    data: &NbtCompound,
    key: &str,
    read: impl Fn(&NbtCompound) -> Option<T>,
) -> Vec<T> {
    data.get_list(key)
        .unwrap_or_default()
        .iter()
        .filter_map(|tag| {
            let entry = tag.extract_compound().and_then(&read);
            if entry.is_none() {
                warn!("Skipping an invalid entry of {key} in {SAVE_FILE}");
            }
            entry
        })
        .collect()
}

fn write_entries<'a, T: 'a>(
    entries: impl Iterator<Item = &'a T>,
    write: impl Fn(&T) -> NbtCompound,
) -> Vec<NbtTag> {
    entries
        .map(|entry| NbtTag::Compound(write(entry)))
        .collect()
}

fn read_objective(tag: &NbtCompound) -> Option<ScoreboardObjective> {
    let render_type = match tag.get_string("RenderType") {
        Some("hearts") => RenderType::Hearts,
        _ => RenderType::Integer,
    };
    let mut objective = ScoreboardObjective::new(
        tag.get_string("Name")?,
        read_component(tag, "DisplayName")?,
        render_type,
        read_number_format(tag),
        tag.get_string("CriteriaName").unwrap_or(DEFAULT_CRITERION),
    );
    objective.display_auto_update = read_flag(tag, "display_auto_update", false);
    Some(objective)
}

fn write_objective(objective: &ScoreboardObjective) -> NbtCompound {
    let mut tag = NbtCompound::new();
    tag.put_string("Name", objective.name.clone());
    if objective.criterion != DEFAULT_CRITERION {
        tag.put_string("CriteriaName", objective.criterion.clone());
    }
    tag.put("DisplayName", component_tag(&objective.display_name));
    if objective.render_type == RenderType::Hearts {
        tag.put_string("RenderType", "hearts".to_owned());
    }
    write_flag(
        &mut tag,
        "display_auto_update",
        objective.display_auto_update,
        false,
    );
    write_number_format(&mut tag, objective.number_format.as_ref());
    tag
}

fn read_score(tag: &NbtCompound) -> Option<ScoreboardScore> {
    let mut score = ScoreboardScore::new(
        tag.get_string("Name")?,
        tag.get_string("Objective")?,
        VarInt(tag.get_numeric_int("Score").unwrap_or_default()),
        read_component(tag, "display"),
        read_number_format(tag),
    );
    score.locked = read_flag(tag, "Locked", false);
    Some(score)
}

fn write_score(score: &ScoreboardScore) -> NbtCompound {
    let mut tag = NbtCompound::new();
    tag.put_string("Name", score.entity_name.clone());
    tag.put_string("Objective", score.objective_name.clone());
    if score.value.0 != 0 {
        tag.put_int("Score", score.value.0);
    }
    write_flag(&mut tag, "Locked", score.locked, false);
    if let Some(display_name) = &score.display_name {
        tag.put("display", component_tag(display_name));
    }
    write_number_format(&mut tag, score.number_format.as_ref());
    tag
}

fn read_team(tag: &NbtCompound) -> Option<Team> {
    let name = tag.get_string("Name")?.to_owned();
    let mut options = 0;
    if read_flag(tag, "AllowFriendlyFire", true) {
        options |= Team::ALLOW_FRIENDLY_FIRE;
    }
    if read_flag(tag, "SeeFriendlyInvisibles", true) {
        options |= Team::SEE_FRIENDLY_INVISIBLES;
    }
    let visibility = |key| {
        tag.get_string(key)
            .and_then(NameTagVisibility::from_name)
            .unwrap_or(NameTagVisibility::Always)
    };
    Some(Team {
        display_name: read_component(tag, "DisplayName")
            .unwrap_or_else(|| TextComponent::text(name.clone())),
        options,
        nametag_visibility: visibility("NameTagVisibility"),
        death_message_visibility: visibility("DeathMessageVisibility"),
        collision_rule: tag
            .get_string("CollisionRule")
            .and_then(CollisionRule::from_name)
            .unwrap_or(CollisionRule::Always),
        color: tag
            .get_string("TeamColor")
            .and_then(|color| NamedColor::try_from(color).ok()),
        player_prefix: read_component(tag, "MemberNamePrefix").unwrap_or_else(TextComponent::empty),
        player_suffix: read_component(tag, "MemberNameSuffix").unwrap_or_else(TextComponent::empty),
        players: tag
            .get_list("Players")
            .unwrap_or_default()
            .iter()
            .filter_map(|player| player.extract_string().map(str::to_owned))
            .collect(),
        name,
    })
}

fn write_team(team: &Team) -> NbtCompound {
    let mut tag = NbtCompound::new();
    tag.put_string("Name", team.name.clone());
    tag.put("DisplayName", component_tag(&team.display_name));
    if let Some(color) = team.color {
        tag.put_string("TeamColor", color.name().to_owned());
    }
    write_flag(
        &mut tag,
        "AllowFriendlyFire",
        team.is_allow_friendly_fire(),
        true,
    );
    write_flag(
        &mut tag,
        "SeeFriendlyInvisibles",
        team.can_see_friendly_invisibles(),
        true,
    );
    for (key, affix) in [
        ("MemberNamePrefix", &team.player_prefix),
        ("MemberNameSuffix", &team.player_suffix),
    ] {
        if *affix != TextComponent::empty() {
            tag.put(key, component_tag(affix));
        }
    }
    for (key, visibility) in [
        ("NameTagVisibility", team.nametag_visibility),
        ("DeathMessageVisibility", team.death_message_visibility),
    ] {
        if visibility != NameTagVisibility::Always {
            tag.put_string(key, visibility.to_str().to_owned());
        }
    }
    if team.collision_rule != CollisionRule::Always {
        tag.put_string("CollisionRule", team.collision_rule.to_str().to_owned());
    }
    if !team.players.is_empty() {
        let players = team.players.iter().map(|player| NbtTag::from(&**player));
        tag.put_list("Players", players.collect());
    }
    tag
}

fn read_flag(tag: &NbtCompound, key: &str, default: bool) -> bool {
    tag.get_numeric_byte(key)
        .map_or(default, |value| value != 0)
}

fn write_flag(tag: &mut NbtCompound, key: &str, value: bool, default: bool) {
    if value != default {
        tag.put_bool(key, value);
    }
}

fn read_component(tag: &NbtCompound, key: &str) -> Option<TextComponent> {
    TextComponent::try_from_nbt(tag.get(key)?).ok()
}

fn component_tag(component: &TextComponent) -> NbtTag {
    component.to_nbt_tag_for_version(&CURRENT_MC_VERSION)
}

/// `NumberFormatTypes.CODEC`, which keeps the fields of a style next to `type`.
fn read_number_format(tag: &NbtCompound) -> Option<NumberFormat> {
    let format = tag.get("format")?;
    let fields = format.extract_compound()?;
    match fields.get_string("type")? {
        "minecraft:blank" => Some(NumberFormat::Blank),
        "minecraft:styled" => Style::try_from_nbt(format).ok().map(NumberFormat::Styled),
        "minecraft:fixed" => read_component(fields, "value").map(NumberFormat::Fixed),
        _ => None,
    }
}

fn write_number_format(tag: &mut NbtCompound, format: Option<&NumberFormat>) {
    let Some(format) = format else {
        return;
    };
    let (name, mut fields) = match format {
        NumberFormat::Blank => ("minecraft:blank", NbtCompound::new()),
        NumberFormat::Styled(style) => (
            "minecraft:styled",
            style.to_nbt_compound_for_version(&CURRENT_MC_VERSION),
        ),
        NumberFormat::Fixed(value) => {
            let mut fields = NbtCompound::new();
            fields.put("value", component_tag(value));
            ("minecraft:fixed", fields)
        }
    };
    fields.put_string("type", name.to_owned());
    tag.put_compound("format", fields);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::{snbt::SnbtParser, string_reader::StringReader};

    /// What vanilla 26.4.1 writes, with the lists sorted by name.
    const VANILLA: &str = r##"{
        DisplaySlots: {below_name: "hp", sidebar: "kills", "sidebar.team.dark_red": "plain"},
        Objectives: [
            {CriteriaName: "health", DisplayName: "Health", Name: "hp", RenderType: "hearts"},
            {CriteriaName: "playerKillCount", DisplayName: {bold: 1b, color: "gold", text: "Kills"}, Name: "kills", display_auto_update: 1b, format: {bold: 1b, color: "green", type: "minecraft:styled"}},
            {DisplayName: "plain", Name: "plain", format: {type: "minecraft:blank"}},
            {CriteriaName: "trigger", DisplayName: {translate: "item.minecraft.diamond"}, Name: "trig", format: {type: "minecraft:fixed", value: {italic: 1b, text: "x"}}}
        ],
        PlayerScores: [
            {Locked: 1b, Name: "#total", Objective: "plain", Score: -3},
            {Locked: 1b, Name: "Alex", Objective: "kills", Score: 7, display: {color: "red", text: "A"}, format: {type: "minecraft:fixed", value: "seven"}},
            {Name: "Steve", Objective: "trig"}
        ],
        Teams: [
            {DisplayName: "fresh", Name: "fresh"},
            {AllowFriendlyFire: 0b, CollisionRule: "pushOwnTeam", DeathMessageVisibility: "never", DisplayName: {color: "red", text: "Red Team"}, MemberNamePrefix: "[R] ", MemberNameSuffix: {color: "red", text: "!"}, Name: "red", NameTagVisibility: "hideForOtherTeams", Players: ["Alex"], SeeFriendlyInvisibles: 0b, TeamColor: "red"}
        ]
    }"##;

    fn parse(snbt: &str) -> Result<NbtCompound, String> {
        match SnbtParser::parse_for_commands(&mut StringReader::new(snbt)) {
            Ok(NbtTag::Compound(data)) => Ok(data),
            Ok(_) => Err("not a compound".to_string()),
            Err(error) => Err(error.message.get_text()),
        }
    }

    #[test]
    fn vanilla_scoreboard_survives_loading_and_saving() -> Result<(), String> {
        let vanilla = parse(VANILLA)?;
        let scoreboard = Scoreboard::from_nbt(&vanilla);

        let alex = scoreboard.get_score("Alex", "kills").ok_or("Alex")?;
        assert_eq!((alex.value, alex.locked), (VarInt(7), true));
        let steve = scoreboard.get_score("Steve", "trig").ok_or("Steve")?;
        assert_eq!((steve.value, steve.locked), (VarInt(0), false));
        let fresh = scoreboard.get_team("fresh").ok_or("fresh")?;
        assert!(fresh.is_allow_friendly_fire() && fresh.can_see_friendly_invisibles());
        assert_eq!(fresh.color, None);
        let red = scoreboard.get_team("red").ok_or("red")?;
        assert_eq!(red.nametag_visibility, NameTagVisibility::HideForOtherTeams);
        assert_eq!(red.death_message_visibility, NameTagVisibility::Never);

        let mut saved = scoreboard.to_nbt();
        for key in ["Objectives", "PlayerScores", "Teams"] {
            let mut entries = saved.get_list(key).ok_or(key)?.to_vec();
            entries.sort_by_key(|entry| {
                let name = entry
                    .extract_compound()
                    .and_then(|tag| tag.get_string("Name"));
                name.map(str::to_owned)
            });
            saved.put_list(key, entries);
        }
        assert_eq!(saved, vanilla);
        Ok(())
    }

    #[test]
    fn invalid_entries_do_not_cost_the_others() -> Result<(), String> {
        let scoreboard = Scoreboard::from_nbt(&parse(
            r#"{
                DisplaySlots: {sidebar: "gone", list: "kills"},
                Objectives: [{Name: "nameless"}, {DisplayName: "Kills", Name: "kills"}],
                PlayerScores: [{Name: "Alex", Objective: "gone"}, {Name: "Alex", Objective: "kills"}],
                Teams: [{Name: "red", Players: ["Alex", "Steve"]}, {Name: "blue", Players: ["Alex"]}]
            }"#,
        )?);

        assert_eq!(scoreboard.get_objectives().len(), 1);
        assert_eq!(scoreboard.get_scores_for_entity("Alex").len(), 1);
        assert_eq!(scoreboard.get_display_slots().len(), 1);
        // Vanilla lets an entity leave its team when it joins the next one.
        let players = |name| scoreboard.get_team(name).map(|team| team.players.clone());
        assert_eq!(players("red"), Some(vec!["Steve".to_string()]));
        assert_eq!(players("blue"), Some(vec!["Alex".to_string()]));
        Ok(())
    }
}
