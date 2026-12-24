//! Custom boss bars, shared with `/bossbar`.

use std::sync::{MutexGuard, PoisonError};

use puffkin_core::world::{
    bossbar::{Bossbar, BossbarColor, BossbarDivisions},
    custom_bossbar::{BossbarUpdateError, CustomBossbar, CustomBossbars},
};
use soulshale_abi::{
    Items, Str, Uuid,
    bossbars::{BossBarInfo, BossBarState, bossbar_color, bossbar_style},
};
use soulshale_plugin_host::{
    Text,
    api::{self, Caller, Error, Result},
};

use crate::{convert, server::GameServer};

fn unknown() -> Error {
    Error::not_found("no such boss bar")
}

/// Setting what is set already is no failure for a plugin.
fn done(result: &std::result::Result<(), BossbarUpdateError>) -> Result<()> {
    match result {
        Err(BossbarUpdateError::InvalidResourceLocation(_)) => Err(unknown()),
        _ => Ok(()),
    }
}

/// `key` in the plugin's own namespace unless it names one.
fn full(caller: Caller<'_>, key: &str) -> String {
    if key.contains(':') {
        key.to_owned()
    } else {
        format!("{}:{key}", caller.id())
    }
}

const fn color(color: BossbarColor) -> u32 {
    match color {
        BossbarColor::Pink => bossbar_color::PINK,
        BossbarColor::Blue => bossbar_color::BLUE,
        BossbarColor::Red => bossbar_color::RED,
        BossbarColor::Green => bossbar_color::GREEN,
        BossbarColor::Yellow => bossbar_color::YELLOW,
        BossbarColor::Purple => bossbar_color::PURPLE,
        BossbarColor::White => bossbar_color::WHITE,
    }
}

pub const fn to_color(color: u32) -> Option<BossbarColor> {
    Some(match color {
        bossbar_color::PINK => BossbarColor::Pink,
        bossbar_color::BLUE => BossbarColor::Blue,
        bossbar_color::RED => BossbarColor::Red,
        bossbar_color::GREEN => BossbarColor::Green,
        bossbar_color::YELLOW => BossbarColor::Yellow,
        bossbar_color::PURPLE => BossbarColor::Purple,
        bossbar_color::WHITE => BossbarColor::White,
        _ => return None,
    })
}

const fn style(style: BossbarDivisions) -> u32 {
    match style {
        BossbarDivisions::NoDivision => bossbar_style::PROGRESS,
        BossbarDivisions::Notches6 => bossbar_style::NOTCHED_6,
        BossbarDivisions::Notches10 => bossbar_style::NOTCHED_10,
        BossbarDivisions::Notches12 => bossbar_style::NOTCHED_12,
        BossbarDivisions::Notches20 => bossbar_style::NOTCHED_20,
    }
}

pub const fn to_style(style: u32) -> Option<BossbarDivisions> {
    Some(match style {
        bossbar_style::PROGRESS => BossbarDivisions::NoDivision,
        bossbar_style::NOTCHED_6 => BossbarDivisions::Notches6,
        bossbar_style::NOTCHED_10 => BossbarDivisions::Notches10,
        bossbar_style::NOTCHED_12 => BossbarDivisions::Notches12,
        bossbar_style::NOTCHED_20 => BossbarDivisions::Notches20,
        _ => return None,
    })
}

fn state(bar: &CustomBossbar) -> BossBarState {
    BossBarState {
        size: convert::size_of::<BossBarState>(),
        value: bar.value,
        max: bar.max,
        color: color(bar.bossbar_data.color),
        style: style(bar.bossbar_data.division),
        visible: bar.visible.into(),
    }
}

impl GameServer {
    fn bars(&self) -> MutexGuard<'_, CustomBossbars> {
        self.server
            .bossbars
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn bar(&self, key: &str) -> Result<CustomBossbar> {
        self.bars().get_bossbar(key).ok_or_else(unknown)
    }
}

impl api::BossBarsGlobal for GameServer {
    fn create(&self, caller: &Caller<'_>, key: &str, name: Text<'_>) -> Result<()> {
        let key = full(*caller, key);
        let mut bars = self.bars();
        if bars.has_bossbar(&key) {
            return Err(Error::invalid("the boss bar exists"));
        }
        bars.create_bossbar(key, Bossbar::new(convert::text(name)));
        drop(bars);
        Ok(())
    }

    fn remove(&self, caller: &Caller<'_>, key: &str) -> Result<()> {
        let key = full(*caller, key);
        done(&self.bars().remove_bossbar(&self.server, key))
    }

    fn get(&self, caller: &Caller<'_>, key: &str) -> Result<BossBarState> {
        self.bar(&full(*caller, key)).map(|bar| state(&bar))
    }

    fn set(&self, caller: &Caller<'_>, key: &str, state: &BossBarState) -> Result<()> {
        let key = full(*caller, key);
        let color = to_color(state.color).ok_or_else(|| Error::invalid("no such color"))?;
        let style = to_style(state.style).ok_or_else(|| Error::invalid("no such style"))?;
        let mut bars = self.bars();
        done(&bars.update_max(&self.server, key.clone(), state.max.max(1)))?;
        done(&bars.update_value(&self.server, key.clone(), state.value))?;
        done(&bars.update_color(&self.server, &key, color))?;
        done(&bars.update_style(&self.server, &key, style))?;
        done(&bars.update_visibility(&self.server, key, state.visible != 0))
    }

    fn set_name(&self, caller: &Caller<'_>, key: &str, name: Text<'_>) -> Result<()> {
        let name = convert::text(name);
        done(
            &self
                .bars()
                .update_name(&self.server, &full(*caller, key), &name),
        )
    }

    fn show(&self, caller: &Caller<'_>, key: &str, player: Uuid, shown: bool) -> Result<()> {
        let key = full(*caller, key);
        let player = convert::uuid(player);
        let mut players = self.bar(&key)?.players;
        players.retain(|id| *id != player);
        if shown {
            players.push(player);
        }
        done(&self.bars().set_players(&self.server, key, players))
    }

    fn list(&self, _: &Caller<'_>, out: &mut dyn FnMut(&Str)) -> Result<()> {
        let mut keys: Vec<_> = self.bars().custom_bossbars.keys().cloned().collect();
        keys.sort();
        for key in &keys {
            out(&Str::new(key));
        }
        Ok(())
    }

    fn info(
        &self,
        caller: &Caller<'_>,
        key: &str,
        out: &mut dyn FnMut(&BossBarInfo),
    ) -> Result<()> {
        let key = full(*caller, key);
        let bar = self.bar(&key)?;
        let name = convert::json(&bar.bossbar_data.title);
        let players: Vec<_> = bar
            .players
            .iter()
            .map(|id| convert::abi_uuid(*id))
            .collect();
        out(&BossBarInfo {
            size: convert::size_of::<BossBarInfo>(),
            key: Str::new(&key),
            name: Str::new(&name),
            state: state(&bar),
            players: Items::new(&players),
        });
        Ok(())
    }
}
