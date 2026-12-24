//! Titles: one packet each since 1.17, actions of a single packet before.

use pumpkin_data::packet::CURRENT_MC_VERSION;
use pumpkin_protocol::{
    VarInt,
    ser::{NetworkReadExt, NetworkReadSliceExt, NetworkWriteExt},
};
use pumpkin_util::{text::TextComponent, translation::Locale, version::JavaMinecraftVersion};

use crate::legacy::{LegacyWriteExt, ids::clientbound::play, text};
use crate::translate::chat::system_chat_for_version;

eras! {
    pub enum TitleFormat {
        /// No titles.
        V1_7 = V_1_7_2,
        /// `TITLE` with an action; the action bar is a chat message.
        V1_8 = V_1_8,
        /// The action bar is an action too.
        V1_11 = V_1_11,
        /// A packet for each; same as 26.4.
        V1_17 = V_1_17,
    }
}

/// Actions of `TITLE` from 1.11 on. Before, those after the action bar are one lower.
#[derive(Clone, Copy)]
enum TitleAction {
    Title = 0,
    Subtitle = 1,
    ActionBar = 2,
    Times = 3,
    Clear = 4,
    Reset = 5,
}

impl TitleAction {
    const fn id(self, format: TitleFormat) -> i32 {
        let id = self as i32;
        match format {
            TitleFormat::V1_8 if id > Self::ActionBar as i32 => id - 1,
            _ => id,
        }
    }
}

/// `TITLE` with `data`.
fn title(action: TitleAction, data: &[u8], version: JavaMinecraftVersion) -> (i32, Vec<u8>) {
    let mut out = Vec::with_capacity(data.len() + 1);
    // Writing to a `Vec` can't fail
    let _ = out.write_var_int(&VarInt(action.id(TitleFormat::of(version))));
    out.extend_from_slice(data);
    (play::TITLE.to_id(version), out)
}

fn text_from_current(
    mut payload: &[u8],
    action: TitleAction,
    version: JavaMinecraftVersion,
) -> Option<(i32, Vec<u8>)> {
    let component = payload.get_component(&CURRENT_MC_VERSION).ok()?;
    let format = TitleFormat::of(version);
    if format == TitleFormat::V1_7 {
        return None;
    }
    if format == TitleFormat::V1_8 && matches!(action, TitleAction::ActionBar) {
        // These clients ignore the style of components in the action bar (MC-119145)
        let text = text::to_legacy_string(&component, &version, Locale::EnUs);
        return system_chat_for_version(&TextComponent::text(text), true, version);
    }
    let mut out = Vec::new();
    out.write_component_legacy(&component, &version).ok()?;
    if format >= TitleFormat::V1_17 {
        let packet = match action {
            TitleAction::Subtitle => play::SET_SUBTITLE_TEXT,
            TitleAction::ActionBar => play::SET_ACTION_BAR_TEXT,
            _ => play::SET_TITLE_TEXT,
        };
        return Some((packet.to_id(version), out));
    }
    Some(title(action, &out, version))
}

/// `SET_TITLE_TEXT`.
pub fn title_from_current(payload: &[u8], version: JavaMinecraftVersion) -> Option<(i32, Vec<u8>)> {
    text_from_current(payload, TitleAction::Title, version)
}

/// `SET_SUBTITLE_TEXT`.
pub fn subtitle_from_current(
    payload: &[u8],
    version: JavaMinecraftVersion,
) -> Option<(i32, Vec<u8>)> {
    text_from_current(payload, TitleAction::Subtitle, version)
}

/// `SET_ACTION_BAR_TEXT`.
pub fn action_bar_from_current(
    payload: &[u8],
    version: JavaMinecraftVersion,
) -> Option<(i32, Vec<u8>)> {
    text_from_current(payload, TitleAction::ActionBar, version)
}

/// `SET_TITLES_ANIMATION`: fade in, stay and fade out.
pub fn times_from_current(payload: &[u8], version: JavaMinecraftVersion) -> Option<(i32, Vec<u8>)> {
    match TitleFormat::of(version) {
        TitleFormat::V1_7 => None,
        TitleFormat::V1_17 => Some((play::SET_TITLES_ANIMATION.to_id(version), payload.to_vec())),
        _ => Some(title(TitleAction::Times, payload, version)),
    }
}

/// `CLEAR_TITLES`: whether to reset the times too.
pub fn clear_from_current(
    mut payload: &[u8],
    version: JavaMinecraftVersion,
) -> Option<(i32, Vec<u8>)> {
    match TitleFormat::of(version) {
        TitleFormat::V1_7 => None,
        TitleFormat::V1_17 => Some((play::CLEAR_TITLES.to_id(version), payload.to_vec())),
        _ => {
            let action = if payload.get_bool().ok()? {
                TitleAction::Reset
            } else {
                TitleAction::Clear
            };
            Some(title(action, &[], version))
        }
    }
}

#[cfg(test)]
mod tests {
    use pumpkin_protocol::{ClientPacket, java::client::play::CTitleText};

    use super::*;

    fn text(text: &'static str) -> Vec<u8> {
        let mut out = Vec::new();
        CTitleText::new(&TextComponent::text(text))
            .write_packet_data(&mut out, &CURRENT_MC_VERSION)
            .unwrap();
        out
    }

    #[test]
    fn titles_are_actions_before_1_17() {
        let version = JavaMinecraftVersion::V_1_16_4;
        let (id, payload) = subtitle_from_current(&text("Hi"), version).unwrap();
        assert_eq!(id, play::TITLE.to_id(version));
        assert_eq!(payload, b"\x01\x04\"Hi\"");

        // Times moved down one with the action bar missing
        let times = [0, 0, 0, 5, 0, 0, 0, 20, 0, 0, 0, 5];
        let (_, payload) = times_from_current(&times, version).unwrap();
        assert_eq!(payload[0], 3);
        assert_eq!(payload[1..], times);
        let (_, payload) = times_from_current(&times, JavaMinecraftVersion::V_1_8).unwrap();
        assert_eq!(payload[0], 2);
    }

    #[test]
    fn the_action_bar_is_chat_before_1_11() {
        let version = JavaMinecraftVersion::V_1_10;
        let (id, payload) = action_bar_from_current(&text("Hi"), version).unwrap();
        assert_eq!(id, play::CHAT.to_id(version));
        assert_eq!(payload.last(), Some(&2));
        assert_eq!(
            title_from_current(&text("Hi"), JavaMinecraftVersion::V_1_7_6),
            None
        );
    }
}
