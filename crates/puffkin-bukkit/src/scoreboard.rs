//! The server's scoreboard: objectives, scores and teams.

use std::sync::{MutexGuard, PoisonError};

use pumpkin_core::world::scoreboard::{
    CollisionRule, NameTagVisibility, Scoreboard, ScoreboardObjective, ScoreboardScore, Team,
};
use pumpkin_data::scoreboard::ScoreboardDisplaySlot;
use pumpkin_protocol::{NumberFormat, codec::var_int::VarInt, java::client::play::RenderType};
use pumpkin_util::text::{TextComponent, color::NamedColor};
use soulshale_abi::{
    Items, Str,
    scoreboard::{ObjectiveInfo, ScoreInfo, TeamInfo, number_format, render_type, team_option},
};
use soulshale_plugin_host::{
    Text,
    api::{self, Caller, Error, Result},
};

use crate::{convert, server::GameServer};

/// By `DisplaySlot` id.
const DISPLAY_SLOTS: [ScoreboardDisplaySlot; 19] = [
    ScoreboardDisplaySlot::List,
    ScoreboardDisplaySlot::Sidebar,
    ScoreboardDisplaySlot::BelowName,
    ScoreboardDisplaySlot::TeamBlack,
    ScoreboardDisplaySlot::TeamDarkBlue,
    ScoreboardDisplaySlot::TeamDarkGreen,
    ScoreboardDisplaySlot::TeamDarkAqua,
    ScoreboardDisplaySlot::TeamDarkRed,
    ScoreboardDisplaySlot::TeamDarkPurple,
    ScoreboardDisplaySlot::TeamGold,
    ScoreboardDisplaySlot::TeamGray,
    ScoreboardDisplaySlot::TeamDarkGray,
    ScoreboardDisplaySlot::TeamBlue,
    ScoreboardDisplaySlot::TeamGreen,
    ScoreboardDisplaySlot::TeamAqua,
    ScoreboardDisplaySlot::TeamRed,
    ScoreboardDisplaySlot::TeamLightPurple,
    ScoreboardDisplaySlot::TeamYellow,
    ScoreboardDisplaySlot::TeamWhite,
];

/// `Team.options`, which Blazekin sends as they are.
const FRIENDLY_FIRE: i8 = 1;
const SEE_FRIENDLY_INVISIBLES: i8 = 2;

const VISIBILITIES: [NameTagVisibility; 4] = [
    NameTagVisibility::Always,
    NameTagVisibility::Never,
    NameTagVisibility::HideForOtherTeams,
    NameTagVisibility::HideForOwnTeam,
];
const COLLISIONS: [CollisionRule; 4] = [
    CollisionRule::Always,
    CollisionRule::Never,
    CollisionRule::PushOtherTeams,
    CollisionRule::PushOwnTeam,
];

pub fn no_objective() -> Error {
    Error::not_found("no such objective")
}

pub fn no_team() -> Error {
    Error::not_found("no such team")
}

/// A number format with its value as JSON text.
fn describe(format: Option<&NumberFormat>) -> (u32, String) {
    match format {
        None => (number_format::NONE, String::new()),
        Some(NumberFormat::Blank) => (number_format::BLANK, String::new()),
        Some(NumberFormat::Styled(style)) => {
            let mut text = TextComponent::empty();
            *text.0.style = style.clone();
            (number_format::STYLED, convert::json(&text))
        }
        Some(NumberFormat::Fixed(text)) => (number_format::FIXED, convert::json(text)),
    }
}

pub fn format(format: u32, value: &TextComponent) -> Result<Option<NumberFormat>> {
    Ok(match format {
        number_format::NONE => None,
        number_format::BLANK => Some(NumberFormat::Blank),
        number_format::STYLED => Some(NumberFormat::Styled((*value.0.style).clone())),
        number_format::FIXED => Some(NumberFormat::Fixed(value.clone())),
        _ => return Err(Error::invalid("no such number format")),
    })
}

pub fn display_slot(slot: u32) -> Result<ScoreboardDisplaySlot> {
    DISPLAY_SLOTS
        .get(slot as usize)
        .copied()
        .ok_or_else(|| Error::invalid("no such display slot"))
}

pub fn render_type(kind: u32) -> Result<RenderType> {
    match kind {
        render_type::INTEGER => Ok(RenderType::Integer),
        render_type::HEARTS => Ok(RenderType::Hearts),
        _ => Err(Error::invalid("no such render type")),
    }
}

/// None for a team without color.
pub fn color(name: &str) -> Result<Option<NamedColor>> {
    if name == "reset" {
        return Ok(None);
    }
    let color = NamedColor::try_from(name).map_err(|()| Error::invalid("no such color"))?;
    Ok(Some(color))
}

pub fn visibility(name: &str) -> Result<NameTagVisibility> {
    let found = VISIBILITIES.iter().find(|rule| rule.to_str() == name);
    found
        .copied()
        .ok_or_else(|| Error::invalid("no such visibility"))
}

pub fn collision(name: &str) -> Result<CollisionRule> {
    let found = COLLISIONS.iter().find(|rule| rule.to_str() == name);
    found
        .copied()
        .ok_or_else(|| Error::invalid("no such collision rule"))
}

pub const fn team_options(friendly_fire: bool, see_invisibles: bool) -> i8 {
    (if friendly_fire { FRIENDLY_FIRE } else { 0 })
        | (if see_invisibles {
            SEE_FRIENDLY_INVISIBLES
        } else {
            0
        })
}

/// A team as `PlayerTeam` starts.
pub fn new_team(name: &str) -> Team {
    Team {
        name: name.to_owned(),
        display_name: TextComponent::text(name.to_owned()),
        options: team_options(true, true),
        nametag_visibility: NameTagVisibility::Always,
        death_message_visibility: NameTagVisibility::Always,
        collision_rule: CollisionRule::Always,
        color: None,
        player_prefix: TextComponent::empty(),
        player_suffix: TextComponent::empty(),
        players: Vec::new(),
    }
}

/// Text plugins give as JSON or plain.
fn text(value: &str) -> TextComponent {
    serde_json::from_str(value).unwrap_or_else(|_| TextComponent::text(value.to_owned()))
}

fn flag(options: &mut i8, flag: i8, value: &str) -> Result<()> {
    match value {
        "true" => *options |= flag,
        "false" => *options &= !flag,
        _ => return Err(Error::invalid("neither true nor false")),
    }
    Ok(())
}

fn set_option(team: &mut Team, option: u32, value: &str) -> Result<()> {
    match option {
        team_option::DISPLAY_NAME => team.display_name = text(value),
        team_option::PREFIX => team.player_prefix = text(value),
        team_option::SUFFIX => team.player_suffix = text(value),
        team_option::COLOR => team.color = color(value)?,
        team_option::FRIENDLY_FIRE => flag(&mut team.options, FRIENDLY_FIRE, value)?,
        team_option::SEE_FRIENDLY_INVISIBLES => {
            flag(&mut team.options, SEE_FRIENDLY_INVISIBLES, value)?;
        }
        team_option::NAMETAG_VISIBILITY => {
            team.nametag_visibility = visibility(value)?;
        }
        team_option::DEATH_MESSAGE_VISIBILITY => {
            team.death_message_visibility = visibility(value)?;
        }
        team_option::COLLISION_RULE => {
            team.collision_rule = collision(value)?;
        }
        _ => return Err(Error::unsupported()),
    }
    Ok(())
}

impl GameServer {
    fn scoreboard(&self) -> MutexGuard<'_, Scoreboard> {
        self.server
            .scoreboard
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Changes a score, creating it as 0.
    fn change_score(
        &self,
        objective: &str,
        holder: &str,
        change: impl FnOnce(&mut ScoreboardScore),
    ) -> Result<()> {
        let mut scoreboard = self.scoreboard();
        if scoreboard.get_objective(objective).is_none() {
            return Err(no_objective());
        }
        let mut score = scoreboard
            .get_score(holder, objective)
            .cloned()
            .unwrap_or_else(|| ScoreboardScore::new(holder, objective, VarInt(0), None, None));
        change(&mut score);
        scoreboard.update_score(self.server.as_ref(), score);
        drop(scoreboard);
        Ok(())
    }

    fn change_objective(
        &self,
        name: &str,
        change: impl FnOnce(&mut ScoreboardObjective),
    ) -> Result<()> {
        let mut scoreboard = self.scoreboard();
        let mut objective = scoreboard
            .get_objective(name)
            .cloned()
            .ok_or_else(no_objective)?;
        change(&mut objective);
        scoreboard.update_objective(self.server.as_ref(), objective);
        drop(scoreboard);
        Ok(())
    }
}

impl api::ScoreboardGlobal for GameServer {
    fn objective_add(
        &self,
        _: &Caller<'_>,
        name: &str,
        criterion: &str,
        display: Text<'_>,
    ) -> Result<()> {
        let mut scoreboard = self.scoreboard();
        if scoreboard.get_objective(name).is_some() {
            return Err(Error::invalid("the objective exists"));
        }
        let display = convert::text(display);
        let objective =
            ScoreboardObjective::new(name, display, RenderType::Integer, None, criterion);
        scoreboard.add_objective(self.server.as_ref(), objective);
        drop(scoreboard);
        Ok(())
    }

    fn objective_remove(&self, _: &Caller<'_>, name: &str) -> Result<()> {
        let mut scoreboard = self.scoreboard();
        if scoreboard.get_objective(name).is_none() {
            return Err(no_objective());
        }
        scoreboard.remove_objective(self.server.as_ref(), name);
        drop(scoreboard);
        Ok(())
    }

    fn objective_display(&self, _: &Caller<'_>, slot: u32, name: &str) -> Result<()> {
        let slot = display_slot(slot)?;
        let mut scoreboard = self.scoreboard();
        if !name.is_empty() && scoreboard.get_objective(name).is_none() {
            return Err(no_objective());
        }
        let name = (!name.is_empty()).then_some(name);
        scoreboard.set_display_objective(self.server.as_ref(), slot, name);
        drop(scoreboard);
        Ok(())
    }

    fn objective_set(
        &self,
        _: &Caller<'_>,
        name: &str,
        display: Text<'_>,
        render: u32,
    ) -> Result<()> {
        let render = render_type(render)?;
        let display = convert::text(display);
        self.change_objective(name, |objective| {
            objective.display_name = display;
            objective.render_type = render;
        })
    }

    fn objective_set_format(
        &self,
        _: &Caller<'_>,
        name: &str,
        kind: u32,
        value: Text<'_>,
    ) -> Result<()> {
        let format = format(kind, &convert::text(value))?;
        self.change_objective(name, |objective| objective.number_format = format)
    }

    fn objectives(&self, _: &Caller<'_>, out: &mut dyn FnMut(&ObjectiveInfo)) -> Result<()> {
        // A copy: `out` runs plugin code, which may use the scoreboard
        let (objectives, slots) = {
            let scoreboard = self.scoreboard();
            let mut objectives: Vec<_> = scoreboard.get_objectives().values().cloned().collect();
            objectives.sort_by(|a, b| a.name.cmp(&b.name));
            (objectives, scoreboard.get_display_slots().clone())
        };
        for objective in objectives {
            let shown: Vec<u32> = (0..)
                .zip(DISPLAY_SLOTS)
                .filter(|(_, slot)| slots.get(slot) == Some(&objective.name))
                .map(|(id, _)| id)
                .collect();
            let (format, value) = describe(objective.number_format.as_ref());
            let display = convert::json(&objective.display_name);
            out(&ObjectiveInfo {
                size: convert::size_of::<ObjectiveInfo>(),
                name: Str::new(&objective.name),
                criterion: Str::new(&objective.criterion),
                display: Str::new(&display),
                render_type: match objective.render_type {
                    RenderType::Integer => render_type::INTEGER,
                    RenderType::Hearts => render_type::HEARTS,
                },
                number_format: format,
                format_value: Str::new(&value),
                slots: Items::new(&shown),
            });
        }
        Ok(())
    }

    fn score(&self, _: &Caller<'_>, objective: &str, holder: &str) -> Result<i32> {
        self.scoreboard()
            .get_score_value(holder, objective)
            .ok_or_else(|| Error::not_found("no such score"))
    }

    fn score_set(&self, _: &Caller<'_>, objective: &str, holder: &str, value: i32) -> Result<()> {
        self.change_score(objective, holder, |score| score.value = VarInt(value))
    }

    fn score_reset(&self, _: &Caller<'_>, objective: &str, holder: &str) -> Result<()> {
        let mut scoreboard = self.scoreboard();
        if objective.is_empty() {
            scoreboard.reset_scores_for_entity(self.server.as_ref(), holder);
        } else {
            scoreboard.remove_score(self.server.as_ref(), holder, objective);
        }
        drop(scoreboard);
        Ok(())
    }

    fn score_set_locked(
        &self,
        _: &Caller<'_>,
        objective: &str,
        holder: &str,
        locked: bool,
    ) -> Result<()> {
        self.change_score(objective, holder, |score| score.locked = locked)
    }

    fn score_set_display(
        &self,
        _: &Caller<'_>,
        objective: &str,
        holder: &str,
        display: Text<'_>,
    ) -> Result<()> {
        let display = convert::optional_text(display);
        self.change_score(objective, holder, |score| score.display_name = display)
    }

    fn score_set_format(
        &self,
        _: &Caller<'_>,
        objective: &str,
        holder: &str,
        kind: u32,
        value: Text<'_>,
    ) -> Result<()> {
        let format = format(kind, &convert::text(value))?;
        self.change_score(objective, holder, |score| score.number_format = format)
    }

    fn scores(
        &self,
        _: &Caller<'_>,
        objective: &str,
        out: &mut dyn FnMut(&ScoreInfo),
    ) -> Result<()> {
        let scores: Vec<_> = {
            let scoreboard = self.scoreboard();
            if scoreboard.get_objective(objective).is_none() {
                return Err(no_objective());
            }
            scoreboard
                .get_scores_for_objective(objective)
                .map(|scores| scores.values().cloned().collect())
                .unwrap_or_default()
        };
        for score in scores {
            let (format, value) = describe(score.number_format.as_ref());
            let display = score.display_name.as_ref().map(convert::json);
            out(&ScoreInfo {
                size: convert::size_of::<ScoreInfo>(),
                holder: Str::new(&score.entity_name),
                value: score.value.0,
                locked: score.locked.into(),
                display: Str::new(display.as_deref().unwrap_or_default()),
                number_format: format,
                format_value: Str::new(&value),
            });
        }
        Ok(())
    }

    fn holders(&self, _: &Caller<'_>, out: &mut dyn FnMut(&Str)) -> Result<()> {
        let holders: std::collections::BTreeSet<String> = self
            .scoreboard()
            .get_scores()
            .values()
            .flat_map(|scores| scores.keys().cloned())
            .collect();
        for holder in &holders {
            out(&Str::new(holder));
        }
        Ok(())
    }

    fn team_add(&self, _: &Caller<'_>, name: &str) -> Result<()> {
        let mut scoreboard = self.scoreboard();
        if scoreboard.get_team(name).is_some() {
            return Err(Error::invalid("the team exists"));
        }
        scoreboard.add_team(self.server.as_ref(), new_team(name));
        drop(scoreboard);
        Ok(())
    }

    fn team_remove(&self, _: &Caller<'_>, name: &str) -> Result<()> {
        let mut scoreboard = self.scoreboard();
        if scoreboard.get_team(name).is_none() {
            return Err(no_team());
        }
        scoreboard.remove_team(self.server.as_ref(), name);
        drop(scoreboard);
        Ok(())
    }

    fn team_join(&self, _: &Caller<'_>, team: &str, holder: &str) -> Result<()> {
        let mut scoreboard = self.scoreboard();
        if scoreboard.get_team(team).is_none() {
            return Err(no_team());
        }
        scoreboard.add_player_to_team(self.server.as_ref(), team, holder.to_owned());
        drop(scoreboard);
        Ok(())
    }

    fn team_leave(&self, _: &Caller<'_>, holder: &str) -> Result<()> {
        let mut scoreboard = self.scoreboard();
        if let Some(team) = scoreboard.get_entity_team(holder).map(|t| t.name.clone()) {
            scoreboard.remove_player_from_team(self.server.as_ref(), &team, holder);
        }
        drop(scoreboard);
        Ok(())
    }

    fn team_set(&self, _: &Caller<'_>, team: &str, option: u32, value: &str) -> Result<()> {
        let mut scoreboard = self.scoreboard();
        let mut team = scoreboard.get_team(team).cloned().ok_or_else(no_team)?;
        set_option(&mut team, option, value)?;
        scoreboard.update_team(self.server.as_ref(), team);
        drop(scoreboard);
        Ok(())
    }

    fn team_of(&self, _: &Caller<'_>, holder: &str) -> Result<String> {
        self.scoreboard()
            .get_entity_team(holder)
            .map(|team| team.name.clone())
            .ok_or_else(no_team)
    }

    fn teams(&self, _: &Caller<'_>, out: &mut dyn FnMut(&Str)) -> Result<()> {
        // The scoreboard does not keep the order in which teams were made
        let mut teams: Vec<_> = self.scoreboard().get_teams().keys().cloned().collect();
        teams.sort();
        for team in &teams {
            out(&Str::new(team));
        }
        Ok(())
    }

    fn team(&self, _: &Caller<'_>, name: &str, out: &mut dyn FnMut(&TeamInfo)) -> Result<()> {
        let team = self
            .scoreboard()
            .get_team(name)
            .cloned()
            .ok_or_else(no_team)?;
        let display_name = convert::json(&team.display_name);
        let prefix = convert::json(&team.player_prefix);
        let suffix = convert::json(&team.player_suffix);
        let color = team
            .color
            .map_or_else(|| "reset".to_owned(), |color| color.to_string());
        let members: Vec<_> = team.players.iter().map(|name| Str::new(name)).collect();
        out(&TeamInfo {
            size: convert::size_of::<TeamInfo>(),
            name: Str::new(&team.name),
            display_name: Str::new(&display_name),
            prefix: Str::new(&prefix),
            suffix: Str::new(&suffix),
            color: Str::new(&color),
            friendly_fire: team.is_allow_friendly_fire().into(),
            see_friendly_invisibles: team.can_see_friendly_invisibles().into(),
            nametag_visibility: Str::new(team.nametag_visibility.to_str()),
            death_message_visibility: Str::new(team.death_message_visibility.to_str()),
            collision_rule: Str::new(team.collision_rule.to_str()),
            members: Items::new(&members),
        });
        Ok(())
    }
}
