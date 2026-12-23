//! Reads and writes `custom_boss_events.dat`, like vanilla's `CustomBossEvents`.
//!
//! Vanilla leaves out every value that equals its default, and so does this.

use std::path::Path;

use pumpkin_data::packet::CURRENT_MC_VERSION;
use pumpkin_nbt::{compound::NbtCompound, tag::NbtTag};
use pumpkin_util::text::TextComponent;
use pumpkin_world::world_info::{
    WorldInfoError,
    data_files::{read_or_set_aside, write_saved_data},
};
use tracing::warn;

use super::{CustomBossbar, CustomBossbars, progress};
use crate::world::bossbar::{Bossbar, BossbarColor, BossbarDivisions, BossbarFlags};

const SAVE_FILE: &str = "custom_boss_events.dat";

const DEFAULT_MAX: i32 = 100;

const FLAGS: [(&str, BossbarFlags); 3] = [
    ("DarkenScreen", BossbarFlags::DARKEN_SKY),
    ("PlayBossMusic", BossbarFlags::DRAGON_BAR),
    ("CreateWorldFog", BossbarFlags::CREATE_FOG),
];

impl CustomBossbars {
    pub(crate) fn load(level_folder: &Path) -> Self {
        read_or_set_aside(level_folder, SAVE_FILE)
            .map(|data| Self::from_nbt(&data))
            .unwrap_or_default()
    }

    pub(crate) fn save(&self, level_folder: &Path) -> Result<(), WorldInfoError> {
        write_saved_data(level_folder, SAVE_FILE, self.to_nbt())
    }

    fn from_nbt(data: &NbtCompound) -> Self {
        let mut bossbars = Self::new();
        for (id, tag) in &data.child_tags {
            let Some(bossbar) = tag
                .extract_compound()
                .and_then(|tag| read_bossbar(id.to_string(), tag))
            else {
                warn!("Skipping the invalid boss bar {id} in {SAVE_FILE}");
                continue;
            };
            bossbars.replace_bossbar(id.to_string(), bossbar);
        }
        bossbars
    }

    fn to_nbt(&self) -> NbtCompound {
        self.custom_bossbars
            .iter()
            .map(|(id, bossbar)| (id.clone(), NbtTag::Compound(write_bossbar(bossbar))))
            .collect()
    }
}

fn read_bossbar(id: String, tag: &NbtCompound) -> Option<CustomBossbar> {
    let is_set = |key| tag.get_numeric_byte(key).is_some_and(|value| value != 0);
    let value = tag.get_numeric_int("Value").unwrap_or_default();
    let max = tag.get_numeric_int("Max").unwrap_or(DEFAULT_MAX);

    let mut bossbar = Bossbar::new(TextComponent::try_from_nbt(tag.get("Name")?).ok()?);
    bossbar.health = progress(value, max);
    bossbar.color = tag
        .get_string("Color")
        .and_then(BossbarColor::from_name)
        .unwrap_or(BossbarColor::White);
    bossbar.division = tag
        .get_string("Overlay")
        .and_then(BossbarDivisions::from_name)
        .unwrap_or(BossbarDivisions::NoDivision);
    for (key, flag) in FLAGS {
        bossbar.flags.set(flag, is_set(key));
    }

    Some(CustomBossbar {
        namespace: id,
        bossbar_data: bossbar,
        max,
        value,
        visible: is_set("Visible"),
        players: tag
            .get_list("Players")
            .unwrap_or_default()
            .iter()
            .filter_map(NbtTag::extract_uuid)
            .collect(),
    })
}

fn write_bossbar(bossbar: &CustomBossbar) -> NbtCompound {
    let data = &bossbar.bossbar_data;
    let mut tag = NbtCompound::new();
    tag.put(
        "Name",
        data.title.to_nbt_tag_for_version(&CURRENT_MC_VERSION),
    );
    if bossbar.visible {
        tag.put_bool("Visible", true);
    }
    if bossbar.value != 0 {
        tag.put_int("Value", bossbar.value);
    }
    if bossbar.max != DEFAULT_MAX {
        tag.put_int("Max", bossbar.max);
    }
    if data.color != BossbarColor::White {
        tag.put_string("Color", data.color.to_str().to_owned());
    }
    if data.division != BossbarDivisions::NoDivision {
        tag.put_string("Overlay", data.division.to_str().to_owned());
    }
    for (key, flag) in FLAGS {
        if data.flags.contains(flag) {
            tag.put_bool(key, true);
        }
    }
    if !bossbar.players.is_empty() {
        let players = bossbar.players.iter().copied().map(NbtTag::uuid);
        tag.put_list("Players", players.collect());
    }
    tag
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;
    use crate::command::{snbt::SnbtParser, string_reader::StringReader};

    /// What vanilla 26.4.1 writes.
    const VANILLA: &str = r#"{
        "minecraft:event": {Color: "purple", CreateWorldFog: 1b, DarkenScreen: 1b, Max: 120, Name: {color: "aqua", text: "Event"}, Overlay: "notched_12", PlayBossMusic: 1b, Players: [[I; 19088743, -1985229329, -19088744, 1985229328]], Value: 30, Visible: 1b},
        "my.pack:sub/bar": {Name: "plain"}
    }"#;

    #[test]
    fn vanilla_boss_bars_survive_loading_and_saving() -> Result<(), String> {
        let vanilla = SnbtParser::parse_for_commands(&mut StringReader::new(VANILLA))
            .map_err(|error| error.message.get_text())?;
        let bossbars = CustomBossbars::from_nbt(vanilla.extract_compound().ok_or("a compound")?);

        let event = bossbars.get_bossbar("minecraft:event").ok_or("event")?;
        assert_eq!(event.bossbar_data.health, 0.25);
        let player = Uuid::from_u128(0x0123_4567_89ab_cdef_fedc_ba98_7654_3210);
        assert_eq!(event.players, [player]);
        let plain = bossbars.get_bossbar("my.pack:sub/bar").ok_or("plain")?;
        assert_eq!((plain.max, plain.visible), (100, false));

        assert_eq!(NbtTag::Compound(bossbars.to_nbt()), vanilla);
        Ok(())
    }
}
