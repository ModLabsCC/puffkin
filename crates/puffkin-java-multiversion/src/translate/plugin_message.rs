//! Custom payload channel names and 1.7 length framing.

use puffkin_protocol::{
    VarInt,
    ser::{NetworkReadExt, NetworkReadSliceExt, NetworkWriteExt},
};
use puffkin_util::version::JavaMinecraftVersion;

use super::{inventory::read_book, item::nbt::edited_book};
use crate::legacy::ids::{clientbound, serverbound::play};

const CURRENT_BRAND: &str = "minecraft:brand";
const LEGACY_BRAND: &str = "MC|Brand";
/// Channels that have another name since 1.13, and the one before.
const RENAMED: [(&str, &str); 2] = [
    (CURRENT_BRAND, LEGACY_BRAND),
    ("bungeecord:main", "BungeeCord"),
];

/// Channels to their names before 1.13, with `u16` length framing on 1.7.
pub fn from_current(payload: &[u8], version: JavaMinecraftVersion) -> Option<Vec<u8>> {
    if version >= JavaMinecraftVersion::V_1_13 {
        return None;
    }
    let mut reader = payload;
    let channel = reader.get_str_borrowed().ok()?;
    let renamed = RENAMED.iter().find(|(current, _)| channel == *current);
    let legacy_channel = if let Some((_, legacy)) = renamed {
        legacy
    } else if channel.len() <= 20 && !channel.contains(':') {
        channel
    } else {
        return None;
    };
    let mut out = Vec::with_capacity(legacy_channel.len() + 4 + reader.len());
    out.write_string(legacy_channel).ok()?;
    if version <= JavaMinecraftVersion::V_1_7_6 {
        let len = u16::try_from(reader.len()).ok()?;
        out.write_u16_be(len).ok()?;
    }
    out.extend_from_slice(reader);
    Some(out)
}

/// Channels to their names since 1.13, stripping 1.7 `u16` length framing.
pub fn to_current(payload: &[u8], version: JavaMinecraftVersion) -> Option<Vec<u8>> {
    if version >= JavaMinecraftVersion::V_1_13 {
        return None;
    }
    let mut reader = payload;
    let channel = reader.get_str_borrowed().ok()?;
    if version <= JavaMinecraftVersion::V_1_7_6 {
        let len = usize::from(reader.get_u16_be().ok()?);
        reader = reader.get(..len)?;
    }
    let mapped_storage;
    let renamed = RENAMED.iter().find(|(_, legacy)| channel == *legacy);
    let modern_channel = if let Some((current, _)) = renamed {
        current
    } else if channel.contains(':') {
        channel
    } else {
        let sanitized: String = channel
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '/') {
                    c.to_ascii_lowercase()
                } else {
                    '_'
                }
            })
            .collect();
        mapped_storage = format!("legacy:{sanitized}");
        &mapped_storage
    };
    let mut out = Vec::with_capacity(modern_channel.len() + 2 + reader.len());
    out.write_string(modern_channel).ok()?;
    out.extend_from_slice(reader);
    Some(out)
}

/// Play messages from before 1.13 that are packets of their own now. `None` for any other channel.
// TODO: MC|AdvCmd, MC|AutoCmd and MC|Struct (operators)
pub fn play_packet_to_current(
    mut payload: &[u8],
    version: JavaMinecraftVersion,
) -> Option<(i32, Vec<u8>)> {
    if version >= JavaMinecraftVersion::V_1_13 {
        return None;
    }
    let channel = payload.get_str_borrowed().ok()?;
    if version <= JavaMinecraftVersion::V_1_7_6 {
        let len = usize::from(payload.get_u16_be().ok()?);
        payload = payload.get(..len)?;
    }
    let mut out = Vec::new();
    let id = match channel {
        "MC|ItemName" => {
            // The whole message is the name in 1.7
            let item_name = if version <= JavaMinecraftVersion::V_1_7_6 {
                str::from_utf8(payload).ok()?
            } else {
                payload.get_str_borrowed().ok()?
            };
            out.write_string(item_name).ok()?;
            play::RENAME_ITEM
        }
        "MC|TrSel" => {
            out.write_var_int(&VarInt(payload.get_i32_be().ok()?))
                .ok()?;
            play::SELECT_TRADE
        }
        "MC|Beacon" => {
            // Counted from 1, 0 without
            for _ in 0..2 {
                let effect = payload.get_i32_be().ok()?;
                out.write_bool(effect > 0).ok()?;
                if effect > 0 {
                    out.write_var_int(&VarInt(effect - 1)).ok()?;
                }
            }
            play::SET_BEACON
        }
        "MC|BEdit" | "MC|BSign" => {
            let book = read_book(&mut payload, version)?;
            out = edited_book(&book, channel == "MC|BSign", version)?;
            play::EDIT_BOOK
        }
        _ => return None,
    };
    Some((id.current(), out))
}

/// `OPEN_BOOK` (1.14), as `(client packet id, payload)`: a plugin message for older clients. `None`
/// for 1.7, which opens books by itself.
pub fn open_book_from_current(
    hand: &[u8],
    version: JavaMinecraftVersion,
) -> Option<(i32, Vec<u8>)> {
    let open = clientbound::play::OPEN_BOOK.to_id(version);
    if open != -1 {
        return Some((open, hand.to_vec()));
    }
    let (channel, hand) = if version >= JavaMinecraftVersion::V_1_13 {
        ("minecraft:book_open", hand)
    } else if version >= JavaMinecraftVersion::V_1_9 {
        ("MC|BOpen", hand)
    } else if version >= JavaMinecraftVersion::V_1_8 {
        ("MC|BOpen", &[][..])
    } else {
        return None;
    };
    let mut out = Vec::new();
    out.write_string(channel).ok()?;
    out.extend_from_slice(hand);
    Some((clientbound::play::CUSTOM_PAYLOAD.to_id(version), out))
}

/// Play `CUSTOM_PAYLOAD`: rewrites pre-1.13 channels and keeps 1.13+ payloads intact.
pub fn play_from_current(payload: &[u8], version: JavaMinecraftVersion) -> Option<Vec<u8>> {
    if version >= JavaMinecraftVersion::V_1_13 {
        Some(payload.to_vec())
    } else {
        from_current(payload, version)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn payload(channel: &str, data: &[u8]) -> Vec<u8> {
        let mut buf = Vec::new();
        buf.write_string(channel).unwrap();
        buf.extend_from_slice(data);
        buf
    }

    #[test]
    fn channels_have_other_names_before_1_13() {
        let version = JavaMinecraftVersion::V_1_12_2;
        for (current, legacy) in [
            ("minecraft:brand", "MC|Brand"),
            ("bungeecord:main", "BungeeCord"),
        ] {
            let (current, legacy) = (payload(current, b"data"), payload(legacy, b"data"));
            assert_eq!(from_current(&current, version), Some(legacy.clone()));
            assert_eq!(to_current(&legacy, version), Some(current));
        }
    }

    #[test]
    fn old_channels_become_their_packets() {
        let translate = |channel, data: &[u8], version| {
            play_packet_to_current(&payload(channel, data), version)
        };
        let version = JavaMinecraftVersion::V_1_9_3;
        assert_eq!(
            translate("MC|ItemName", b"\x04Holz", version),
            Some((play::RENAME_ITEM.current(), b"\x04Holz".to_vec()))
        );
        // Length of the message, then the name without its own
        assert_eq!(
            translate("MC|ItemName", b"\0\x04Holz", JavaMinecraftVersion::V_1_7_6),
            Some((play::RENAME_ITEM.current(), b"\x04Holz".to_vec()))
        );
        assert_eq!(
            translate("MC|TrSel", &[0, 0, 0, 2], version),
            Some((play::SELECT_TRADE.current(), vec![2]))
        );
        // Speed without a second effect
        assert_eq!(
            translate("MC|Beacon", &[0, 0, 0, 1, 0, 0, 0, 0], version),
            Some((play::SET_BEACON.current(), vec![1, 0, 0]))
        );
        assert_eq!(translate(LEGACY_BRAND, b"\x07vanilla", version), None);
        assert_eq!(
            translate("MC|ItemName", b"\x04Holz", JavaMinecraftVersion::V_1_13),
            None
        );
    }

    #[test]
    fn brand_stays_on_1_13() {
        let data = payload(CURRENT_BRAND, b"Puffkin");
        assert!(from_current(&data, JavaMinecraftVersion::V_1_13).is_none());
    }
}
