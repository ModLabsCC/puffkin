//! What only some clients see: plugins' own boss bars and scoreboards, and effects that are sent
//! once.

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError, Weak,
        atomic::{AtomicU64, Ordering},
    },
};

use puffkin_core::{
    entity::player::{CustomScoreboard, JavaPlayer, Player},
    world::{
        bossbar::{Bossbar, BossbarFlags},
        scoreboard::{Scoreboard, ScoreboardObjective, ScoreboardScore, ScoreboardTarget, Team},
    },
};
use puffkin_data::block_properties::BLOCK_ENTITY_TYPES;
use puffkin_nbt::compound::NbtCompound;
use puffkin_protocol::{
    BClientPacket, ClientPacket, Label, Link, LinkType,
    codec::var_int::VarInt,
    java::client::play::{
        Animation, CBlockEntityData, CClearTitle, CCustomChatCompletions, CEntityAnimation,
        CEntityStatus, CGameEvent, CHurtAnimation, CInitializeWorldBorder, CLevelEvent,
        CPlayCookieRequest, CPlayServerLinks, CPlayerInfoUpdate, CPlayerLookAt, CRemoveMobEffect,
        CSetBlockDestroyStage, CSetExperience, CSetHealth, CStoreCookie, CSwingArm,
        CTakeItemEntity, CUpdateMobEffect, GameEvent, PlayerAction, PlayerInfoFlags,
    },
};
use soulshale_abi::{
    BlockPos, Key, Str, Uuid, WorldHandle,
    client::{
        AnimationSpec, BarSpec, ClientBorder, LevelEventSpec, LookSpec, ObjectiveSpec, ScoreSpec,
        ServerLink, ShownEffect, TeamSpec, animation, client_limits, level_event_flag, look_flag,
        screen, server_link, team_flag,
    },
    status,
};
use soulshale_plugin_host::api::{self, Caller, Error, Result};

use crate::{bossbars, convert, registry, scoreboard, server::GameServer};

/// How far a level event is noticed, in blocks.
const LEVEL_EVENT_RANGE: f64 = 64.0;
/// The size a border has while nobody set one, for its teleport limit.
const PORTAL_TELEPORT_BOUNDARY: VarInt = VarInt(29_999_984);

fn no_bar() -> Error {
    Error::not_found("no such boss bar")
}

fn no_board() -> Error {
    Error::not_found("no such scoreboard")
}

/// A viewer is one session: a player that joins again has a client that knows nothing.
type Viewers = Vec<Weak<Player>>;

fn is(viewer: &Weak<Player>, player: &Arc<Player>) -> bool {
    std::ptr::eq(viewer.as_ptr(), Arc::as_ptr(player))
}

fn online(viewers: &mut Viewers) -> Vec<Arc<Player>> {
    viewers.retain(|viewer| viewer.strong_count() > 0);
    viewers.iter().filter_map(Weak::upgrade).collect()
}

struct Bar {
    bar: Bossbar,
    viewers: Viewers,
}

struct Board {
    /// What the next viewer gets. Each viewer has a copy, which the server sends again when the
    /// client loses it.
    scoreboard: Scoreboard,
    viewers: Viewers,
}

/// Who learns of a change of a board.
enum Target {
    Nobody,
    Player(Arc<Player>),
}

impl ScoreboardTarget for Target {
    fn send_je<J: ClientPacket + Sync>(&self, packet: &J) {
        if let Self::Player(player) = self {
            ScoreboardTarget::send_je(player, packet);
        }
    }

    fn send_bedrock<B: BClientPacket + Sync>(&self, packet: &B) {
        if let Self::Player(player) = self {
            ScoreboardTarget::send_bedrock(player, packet);
        }
    }
}

/// The boss bars and scoreboards plugins made for single players, by their handles.
#[derive(Default)]
pub struct Views {
    bars: Mutex<HashMap<u64, Bar>>,
    boards: Mutex<HashMap<u64, Board>>,
    last: AtomicU64,
}

impl Views {
    /// Handles start at 1: 0 is the main scoreboard.
    fn handle(&self) -> u64 {
        self.last.fetch_add(1, Ordering::Relaxed) + 1
    }

    fn bars(&self) -> MutexGuard<'_, HashMap<u64, Bar>> {
        self.bars.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn boards(&self) -> MutexGuard<'_, HashMap<u64, Board>> {
        self.boards.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Applies `change` to the board and to what each of its viewers has.
    fn change_board(
        &self,
        board: u64,
        change: impl Fn(&mut Scoreboard, &Target) -> Result<()>,
    ) -> Result<()> {
        let mut boards = self.boards();
        let board = boards.get_mut(&board).ok_or_else(no_board)?;
        change(&mut board.scoreboard, &Target::Nobody)?;
        for player in online(&mut board.viewers) {
            let mut shown = player
                .custom_scoreboard
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if let Some(CustomScoreboard::Java(shown)) = &mut *shown {
                change(shown, &Target::Player(player.clone()))?;
            }
        }
        drop(boards);
        Ok(())
    }

    fn leave_boards(&self, player: &Arc<Player>) {
        for board in self.boards().values_mut() {
            board.viewers.retain(|viewer| !is(viewer, player));
        }
    }
}

fn bossbar(spec: &BarSpec) -> Result<Bossbar> {
    let mut bar = Bossbar::new(convert::raw_text(&spec.name)?);
    bar.health = spec.progress.clamp(0.0, 1.0);
    bar.color = bossbars::to_color(spec.color).ok_or_else(|| Error::invalid("no such color"))?;
    bar.division = bossbars::to_style(spec.style).ok_or_else(|| Error::invalid("no such style"))?;
    let flags = u8::try_from(spec.flags).unwrap_or_default();
    bar.flags = BossbarFlags::from_bits_truncate(flags);
    Ok(bar)
}

fn team(spec: &TeamSpec, players: Vec<String>) -> Result<Team> {
    let name = convert::str_of(&spec.name)?;
    let mut team = scoreboard::new_team(name);
    if let Some(display) = convert::raw_optional_text(&spec.display)? {
        team.display_name = display;
    }
    team.player_prefix = convert::raw_text(&spec.prefix)?;
    team.player_suffix = convert::raw_text(&spec.suffix)?;
    let or = |value: &Str, default: &'static str| {
        let value = convert::str_of(value)?;
        Ok::<_, Error>(if value.is_empty() { default } else { value }.to_owned())
    };
    team.color = scoreboard::color(&or(&spec.color, "reset")?)?;
    team.nametag_visibility = scoreboard::visibility(&or(&spec.nametag_visibility, "always")?)?;
    team.collision_rule = scoreboard::collision(&or(&spec.collision_rule, "always")?)?;
    team.options = scoreboard::team_options(
        spec.flags & team_flag::FRIENDLY_FIRE != 0,
        spec.flags & team_flag::SEE_FRIENDLY_INVISIBLES != 0,
    );
    team.players = players;
    Ok(team)
}

const fn link_type(kind: u32) -> Option<LinkType> {
    Some(match kind {
        server_link::REPORT_BUG => LinkType::BugReport,
        server_link::COMMUNITY_GUIDELINES => LinkType::CommunityGuidelines,
        server_link::SUPPORT => LinkType::Support,
        server_link::STATUS => LinkType::Status,
        server_link::FEEDBACK => LinkType::Feedback,
        server_link::COMMUNITY => LinkType::Community,
        server_link::WEBSITE => LinkType::Website,
        server_link::FORUMS => LinkType::Forums,
        server_link::NEWS => LinkType::News,
        server_link::ANNOUNCEMENTS => LinkType::Announcements,
        _ => return None,
    })
}

impl GameServer {
    /// Sends `packet` to those of `viewers` that are online.
    fn send_to_all<P: ClientPacket + Sync>(&self, viewers: &[Uuid], packet: &P) {
        for player in viewers
            .iter()
            .filter_map(|viewer| self.player(*viewer).ok())
        {
            player.try_send_client_packet(packet);
        }
    }

    fn send_one<P: ClientPacket + Sync>(&self, viewer: Uuid, packet: &P) -> Result<()> {
        self.player(viewer)?.try_send_client_packet(packet);
        Ok(())
    }
}

/// Shows a client a block entity of `kind`, named without its namespace.
pub fn block_entity(pos: BlockPos, kind: &str, nbt: NbtCompound) -> Result<CBlockEntityData> {
    let id = BLOCK_ENTITY_TYPES
        .iter()
        .position(|name| *name == kind)
        .and_then(|id| i32::try_from(id).ok())
        .ok_or_else(|| Error::not_found("no such block entity type"))?;
    let nbt = puffkin_nbt::Nbt::new(String::new(), nbt).write_unnamed();
    Ok(CBlockEntityData::new(
        convert::block_pos(pos),
        VarInt(id),
        nbt.to_vec().into(),
    ))
}

impl api::ClientGlobal for GameServer {
    fn bar_create(&self, _: &Caller<'_>, spec: &BarSpec) -> Result<u64> {
        let bar = Bar {
            bar: bossbar(spec)?,
            viewers: Vec::new(),
        };
        let handle = self.views.handle();
        self.views.bars().insert(handle, bar);
        Ok(handle)
    }

    fn bar_set(&self, _: &Caller<'_>, bar: u64, spec: &BarSpec) -> Result<()> {
        let mut new = bossbar(spec)?;
        let mut bars = self.views.bars();
        let bar = bars.get_mut(&bar).ok_or_else(no_bar)?;
        new.uuid = bar.bar.uuid;
        let old = std::mem::replace(&mut bar.bar, new.clone());
        for player in online(&mut bar.viewers) {
            if old.health.to_bits() != new.health.to_bits() {
                player.update_bossbar_health(&new.uuid, new.health);
            }
            if old.title != new.title {
                player.update_bossbar_title(&new.uuid, new.title.clone());
            }
            if (old.color as u8, old.division as u8) != (new.color as u8, new.division as u8) {
                player.update_bossbar_style(&new.uuid, new.color, new.division);
            }
            if old.flags != new.flags {
                player.update_bossbar_flags(&new.uuid, new.flags);
            }
        }
        drop(bars);
        Ok(())
    }

    fn bar_show(&self, _: &Caller<'_>, bar: u64, viewers: &[Uuid], shown: bool) -> Result<()> {
        let mut bars = self.views.bars();
        let bar = bars.get_mut(&bar).ok_or_else(no_bar)?;
        for player in viewers
            .iter()
            .filter_map(|viewer| self.player(*viewer).ok())
        {
            let known = bar.viewers.iter().position(|viewer| is(viewer, &player));
            match (known, shown) {
                (None, true) => {
                    player.send_bossbar(&bar.bar);
                    bar.viewers.push(Arc::downgrade(&player));
                }
                (Some(index), false) => {
                    player.remove_bossbar(bar.bar.uuid);
                    bar.viewers.swap_remove(index);
                }
                _ => {}
            }
        }
        drop(bars);
        Ok(())
    }

    fn bar_release(&self, _: &Caller<'_>, bar: u64) -> Result<()> {
        let mut bar = self.views.bars().remove(&bar).ok_or_else(no_bar)?;
        for player in online(&mut bar.viewers) {
            player.remove_bossbar(bar.bar.uuid);
        }
        Ok(())
    }

    fn board_create(&self, _: &Caller<'_>) -> Result<u64> {
        let board = Board {
            scoreboard: Scoreboard::new(),
            viewers: Vec::new(),
        };
        let handle = self.views.handle();
        self.views.boards().insert(handle, board);
        Ok(handle)
    }

    fn board_objective(&self, _: &Caller<'_>, board: u64, spec: &ObjectiveSpec) -> Result<()> {
        let objective = ScoreboardObjective::new(
            convert::str_of(&spec.name)?,
            convert::raw_text(&spec.display)?,
            scoreboard::render_type(spec.render_type)?,
            scoreboard::format(spec.number_format, &convert::raw_text(&spec.format_value)?)?,
            "dummy",
        );
        self.views.change_board(board, |board, target| {
            if board.get_objective(&objective.name).is_some() {
                board.update_objective(target, objective.clone());
            } else {
                board.add_objective(target, objective.clone());
            }
            Ok(())
        })
    }

    fn board_objective_remove(&self, _: &Caller<'_>, board: u64, name: &str) -> Result<()> {
        self.views.change_board(board, |board, target| {
            if board.get_objective(name).is_none() {
                return Err(scoreboard::no_objective());
            }
            board.remove_objective(target, name);
            Ok(())
        })
    }

    fn board_display(&self, _: &Caller<'_>, board: u64, slot: u32, objective: &str) -> Result<()> {
        let slot = scoreboard::display_slot(slot)?;
        let objective = (!objective.is_empty()).then_some(objective);
        self.views.change_board(board, |board, target| {
            if objective.is_some_and(|name| board.get_objective(name).is_none()) {
                return Err(scoreboard::no_objective());
            }
            board.set_display_objective(target, slot, objective);
            Ok(())
        })
    }

    fn board_score(
        &self,
        _: &Caller<'_>,
        board: u64,
        objective: &str,
        holder: &str,
        spec: &ScoreSpec,
    ) -> Result<()> {
        let score = ScoreboardScore::new(
            holder,
            objective,
            VarInt(spec.value),
            convert::raw_optional_text(&spec.display)?,
            scoreboard::format(spec.number_format, &convert::raw_text(&spec.format_value)?)?,
        );
        self.views.change_board(board, |board, target| {
            if board.get_objective(objective).is_none() {
                return Err(scoreboard::no_objective());
            }
            board.update_score(target, score.clone());
            Ok(())
        })
    }

    fn board_score_reset(
        &self,
        _: &Caller<'_>,
        board: u64,
        objective: &str,
        holder: &str,
    ) -> Result<()> {
        self.views.change_board(board, |board, target| {
            if objective.is_empty() {
                board.reset_scores_for_entity(target, holder);
            } else {
                board.remove_score(target, holder, objective);
            }
            Ok(())
        })
    }

    fn board_team(&self, _: &Caller<'_>, board: u64, spec: &TeamSpec) -> Result<()> {
        let new = team(spec, Vec::new())?;
        self.views.change_board(board, |board, target| {
            let mut new = new.clone();
            if let Some(old) = board.get_team(&new.name) {
                new.players.clone_from(&old.players);
                board.update_team(target, new);
            } else {
                board.add_team(target, new);
            }
            Ok(())
        })
    }

    fn board_team_remove(&self, _: &Caller<'_>, board: u64, name: &str) -> Result<()> {
        self.views.change_board(board, |board, target| {
            if board.get_team(name).is_none() {
                return Err(scoreboard::no_team());
            }
            board.remove_team(target, name);
            Ok(())
        })
    }

    fn board_team_members(
        &self,
        _: &Caller<'_>,
        board: u64,
        team: &str,
        holders: &[Str],
        add: bool,
    ) -> Result<()> {
        let holders: Vec<_> = holders.iter().map(convert::str_of).collect::<Result<_>>()?;
        self.views.change_board(board, |board, target| {
            if board.get_team(team).is_none() {
                return Err(scoreboard::no_team());
            }
            for holder in &holders {
                if add {
                    board.add_player_to_team(target, team, (*holder).to_owned());
                } else {
                    board.remove_player_from_team(target, team, holder);
                }
            }
            Ok(())
        })
    }

    fn board_show(&self, _: &Caller<'_>, player: Uuid, board: u64) -> Result<()> {
        let player = self.player(player)?;
        let shown = if board == 0 {
            None
        } else {
            let boards = self.views.boards();
            let board = boards.get(&board).ok_or_else(no_board)?;
            if board.viewers.iter().any(|viewer| is(viewer, &player)) {
                return Ok(());
            }
            Some(board.scoreboard.clone())
        };
        self.views.leave_boards(&player);
        if let Some(java) = player.as_java() {
            JavaPlayer::set_scoreboard(&java, shown);
        }
        if let Some(board) = self.views.boards().get_mut(&board) {
            board.viewers.push(Arc::downgrade(&player));
        }
        Ok(())
    }

    fn board_release(&self, _: &Caller<'_>, board: u64) -> Result<()> {
        let mut board = self.views.boards().remove(&board).ok_or_else(no_board)?;
        for player in online(&mut board.viewers) {
            player.reset_scoreboard();
        }
        Ok(())
    }

    fn set_border(
        &self,
        _: &Caller<'_>,
        player: Uuid,
        border: Option<&ClientBorder>,
    ) -> Result<()> {
        let player = self.player(player)?;
        let own = || {
            let world = player.world();
            let own = world
                .worldborder
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            CInitializeWorldBorder::new(
                own.center_x,
                own.center_z,
                own.size,
                own.lerp_target(),
                own.lerp_time().into(),
                VarInt(own.portal_teleport_boundary),
                VarInt(own.warning_blocks),
                VarInt(own.warning_time),
            )
        };
        let packet = border.map_or_else(own, |border| {
            CInitializeWorldBorder::new(
                border.center_x,
                border.center_z,
                border.diameter,
                border.target,
                border.lerp_ticks.into(),
                PORTAL_TELEPORT_BOUNDARY,
                VarInt(border.warning_blocks),
                VarInt(border.warning_time),
            )
        });
        player.try_send_client_packet(&packet);
        Ok(())
    }

    fn animate(
        &self,
        _: &Caller<'_>,
        entity: i32,
        spec: &AnimationSpec,
        viewers: &[Uuid],
    ) -> Result<()> {
        let id = VarInt(entity);
        let plain = |animation| self.send_to_all(viewers, &CEntityAnimation::new(id, animation));
        match spec.kind {
            animation::SWING_MAIN_HAND => self.send_to_all(viewers, &CSwingArm::new(id, false)),
            animation::SWING_OFF_HAND => self.send_to_all(viewers, &CSwingArm::new(id, true)),
            animation::WAKE_UP => plain(Animation::LeaveBed),
            animation::CRITICAL_HIT => plain(Animation::CriticalEffect),
            animation::MAGIC_CRITICAL_HIT => plain(Animation::MagicCriticaleffect),
            animation::HURT => self.send_to_all(viewers, &CHurtAnimation::new(id, spec.yaw)),
            animation::PICKUP => self.send_to_all(
                viewers,
                &CTakeItemEntity::new(VarInt(spec.target), id, VarInt(spec.amount)),
            ),
            animation::ENTITY_EVENT => {
                let event = u8::try_from(spec.data).map_err(|_| Error::invalid("no such event"))?;
                self.send_to_all(viewers, &CEntityStatus::new(entity, event.cast_signed()));
            }
            _ => return Err(Error::invalid("no such animation")),
        }
        Ok(())
    }

    fn block_damage(
        &self,
        _: &Caller<'_>,
        world: WorldHandle,
        pos: BlockPos,
        source: i32,
        stage: i32,
        viewers: &[Uuid],
    ) -> Result<()> {
        let world = self.world(world)?;
        let stage = i8::try_from(stage).unwrap_or(-1);
        let packet = CSetBlockDestroyStage::new(VarInt(source), convert::block_pos(pos), stage);
        for player in viewers
            .iter()
            .filter_map(|viewer| self.player(*viewer).ok())
        {
            if Arc::ptr_eq(&player.world(), &world) {
                player.try_send_client_packet(&packet);
            }
        }
        Ok(())
    }

    fn level_event(
        &self,
        _: &Caller<'_>,
        world: WorldHandle,
        spec: &LevelEventSpec,
        viewers: &[Uuid],
    ) -> Result<()> {
        let world = self.world(world)?;
        let global = spec.flags & level_event_flag::GLOBAL != 0;
        let pos = convert::block_pos(spec.pos);
        let packet = CLevelEvent::new(spec.event, pos, spec.data, global);
        if !viewers.is_empty() {
            self.send_to_all(viewers, &packet);
            return Ok(());
        }
        let near = LEVEL_EVENT_RANGE * LEVEL_EVENT_RANGE;
        for player in world.players.load().iter() {
            if global || player.position().squared_distance_to_vec(&pos.to_f64()) < near {
                player.try_send_client_packet(&packet);
            }
        }
        Ok(())
    }

    fn show_health(
        &self,
        _: &Caller<'_>,
        player: Uuid,
        health: f32,
        food: i32,
        saturation: f32,
    ) -> Result<()> {
        self.send_one(player, &CSetHealth::new(health, VarInt(food), saturation))
    }

    fn show_experience(
        &self,
        _: &Caller<'_>,
        player: Uuid,
        progress: f32,
        level: i32,
        total: i32,
    ) -> Result<()> {
        self.send_one(
            player,
            &CSetExperience::new(progress, VarInt(level), VarInt(total)),
        )
    }

    fn show_effect(
        &self,
        _: &Caller<'_>,
        player: Uuid,
        entity: i32,
        spec: &ShownEffect,
    ) -> Result<()> {
        let effect = registry::effect(spec.effect)?;
        let flags = u8::try_from(spec.flags).unwrap_or_default();
        self.send_one(
            player,
            &CUpdateMobEffect::new(
                VarInt(entity),
                VarInt(i32::from(effect.id)),
                VarInt(spec.amplifier),
                VarInt(spec.duration),
                flags.cast_signed(),
            ),
        )
    }

    fn hide_effect(&self, _: &Caller<'_>, player: Uuid, entity: i32, effect: Key) -> Result<()> {
        let effect = registry::effect(effect)?;
        self.send_one(
            player,
            &CRemoveMobEffect::new(VarInt(entity), VarInt(i32::from(effect.id))),
        )
    }

    fn clear_title(&self, _: &Caller<'_>, player: Uuid, reset: bool) -> Result<()> {
        self.send_one(player, &CClearTitle::new(reset))
    }

    fn show_screen(&self, _: &Caller<'_>, player: Uuid, shown: u32) -> Result<()> {
        let (event, value) = match shown {
            // Without the credits the client goes on at once
            screen::CREDITS => (GameEvent::WinGame, 1.0),
            screen::DEMO => (GameEvent::DemoEvent, 0.0),
            screen::ELDER_GUARDIAN => (GameEvent::PlayElderGuardianMobAppearance, 1.0),
            screen::ELDER_GUARDIAN_SILENT => (GameEvent::PlayElderGuardianMobAppearance, 0.0),
            _ => return Err(Error::invalid("no such screen")),
        };
        self.send_one(player, &CGameEvent::new(event, value))
    }

    fn look_at(&self, _: &Caller<'_>, player: Uuid, spec: &LookSpec) -> Result<()> {
        let anchor = |anchor: u32| VarInt(anchor.cast_signed());
        let pos = spec.pos;
        let packet = if spec.flags & look_flag::AT_ENTITY == 0 {
            CPlayerLookAt::at_position(anchor(spec.anchor), pos.x, pos.y, pos.z)
        } else {
            CPlayerLookAt::at_entity(
                anchor(spec.anchor),
                pos.x,
                pos.y,
                pos.z,
                VarInt(spec.entity),
                anchor(spec.entity_anchor),
            )
        };
        self.send_one(player, &packet)
    }

    fn show_op_level(&self, _: &Caller<'_>, player: Uuid, level: u32) -> Result<()> {
        /// The entity event of level 0; the others follow it.
        const LEVEL_0: i8 = 24;
        let player = self.player(player)?;
        let level = i8::try_from(level.min(4)).unwrap_or_default();
        let id = player.living_entity.entity.entity_id;
        player.try_send_client_packet(&CEntityStatus::new(id, LEVEL_0 + level));
        Ok(())
    }

    fn show_block_entity(
        &self,
        _: &Caller<'_>,
        player: Uuid,
        pos: BlockPos,
        kind: Key,
        nbt: &[u8],
    ) -> Result<()> {
        let packet = block_entity(pos, convert::short_name(kind)?, convert::nbt(nbt)?)?;
        self.send_one(player, &packet)
    }

    fn tab_listed(&self, _: &Caller<'_>, viewer: Uuid, player: Uuid, listed: bool) -> Result<()> {
        let uuid = self.player(player)?.gameprofile.id;
        let actions = [PlayerAction::UpdateListed(listed)];
        let players = [puffkin_protocol::java::client::play::Player {
            uuid,
            actions: &actions,
        }];
        self.send_one(
            viewer,
            &CPlayerInfoUpdate::new(PlayerInfoFlags::UPDATE_LISTED.bits(), &players),
        )
    }

    fn store_cookie(&self, _: &Caller<'_>, player: Uuid, key: &str, value: &[u8]) -> Result<()> {
        if value.len() > client_limits::MAX_COOKIE as usize {
            return Err(Error::new(status::LIMIT, "the cookie is too long"));
        }
        let key = convert::qualified(key).into_owned();
        self.send_one(player, &CStoreCookie::new(&key, value))
    }

    fn request_cookie(&self, _: &Caller<'_>, player: Uuid, key: &str) -> Result<()> {
        let key = convert::qualified(key).into_owned();
        self.send_one(player, &CPlayCookieRequest::new(&key))
    }

    fn server_links(&self, _: &Caller<'_>, player: Uuid, links: &[ServerLink]) -> Result<()> {
        let read = |link: &ServerLink| {
            let label = match link_type(link.kind) {
                Some(kind) => Label::BuiltIn(kind),
                None => Label::TextComponent(Box::new(convert::raw_text(&link.label)?)),
            };
            Ok((label, convert::str_of(&link.url)?.to_owned()))
        };
        let links: Vec<_> = links.iter().map(read).collect::<Result<_>>()?;
        let links: Vec<_> = links
            .iter()
            .map(|(label, url)| Link::new(label.clone(), url))
            .collect();
        self.send_one(player, &CPlayServerLinks::new(&links))
    }

    fn chat_completions(
        &self,
        _: &Caller<'_>,
        player: Uuid,
        action: u32,
        entries: &[Str],
    ) -> Result<()> {
        let entries: Vec<_> = entries.iter().map(convert::str_of).collect::<Result<_>>()?;
        // The interface numbers the actions like the packet
        let action = VarInt(action.cast_signed());
        self.send_one(player, &CCustomChatCompletions::new(action, &entries))
    }
}
