//! `BOSS_EVENT`.

use puffkin_data::packet::CURRENT_MC_VERSION;
use puffkin_protocol::ser::{NetworkReadExt, NetworkReadSliceExt, NetworkWriteExt};
use puffkin_util::version::JavaMinecraftVersion;

use crate::legacy::LegacyWriteExt;

/// Actions that carry a title.
const ADD: i32 = 0;
const UPDATE_TITLE: i32 = 3;

const FLAG_DRAGON_BAR: u8 = 0x02;
/// A flag of its own since 1.13.1, part of the dragon bar before.
const FLAG_FOG: u8 = 0x04;
/// Health, color and division between title and flags.
const STYLE_LEN: usize = size_of::<f32>() + 2;

/// Clients before 1.9 have no boss bars.
pub fn boss_event_from_current(
    mut payload: &[u8],
    version: JavaMinecraftVersion,
) -> Option<Vec<u8>> {
    let uuid = payload.get_uuid().ok()?;
    let action = payload.get_var_int().ok()?;
    let mut out = Vec::new();
    out.write_uuid(&uuid).ok()?;
    out.write_var_int(&action).ok()?;
    if matches!(action.0, ADD | UPDATE_TITLE) {
        let title = payload.get_component(&CURRENT_MC_VERSION).ok()?;
        out.write_component_legacy(&title, &version).ok()?;
    }
    if action.0 == ADD && version < JavaMinecraftVersion::V_1_13_1 {
        let (style, flags) = payload.split_at_checked(STYLE_LEN)?;
        let mut flags = *flags.first()?;
        if flags & FLAG_FOG != 0 {
            flags |= FLAG_DRAGON_BAR;
        }
        out.extend_from_slice(style);
        out.write_u8(flags).ok()?;
    } else {
        out.extend_from_slice(payload);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use puffkin_protocol::{
        ClientPacket, VarInt,
        java::client::play::{BosseventAction, CBossEvent},
    };
    use puffkin_util::text::TextComponent;

    use super::*;

    #[test]
    fn titles_are_json_before_1_20_3() {
        let uuid = uuid::Uuid::from_u128(5);
        let mut current = Vec::new();
        CBossEvent::new(
            &uuid,
            BosseventAction::Add {
                title: TextComponent::text("Hi"),
                health: 1.0,
                color: VarInt(2),
                division: VarInt(1),
                flags: FLAG_FOG,
            },
        )
        .write_packet_data(&mut current, &CURRENT_MC_VERSION)
        .unwrap();

        let start = [uuid.as_bytes(), &b"\0\x04\"Hi\"\x3F\x80\0\0\x02\x01"[..]].concat();
        let translate = |version| boss_event_from_current(&current, version).unwrap();
        assert_eq!(
            translate(JavaMinecraftVersion::V_1_20_2),
            [&start[..], &[FLAG_FOG]].concat()
        );
        assert_eq!(
            translate(JavaMinecraftVersion::V_1_12_2),
            [&start[..], &[FLAG_FOG | FLAG_DRAGON_BAR]].concat()
        );
        assert_eq!(translate(JavaMinecraftVersion::V_1_20_3), current);
    }
}
