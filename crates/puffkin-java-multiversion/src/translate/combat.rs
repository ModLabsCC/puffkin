//! Combat: one packet per event since 1.17, events of a single packet before.

use puffkin_data::packet::CURRENT_MC_VERSION;
use puffkin_protocol::{
    VarInt,
    ser::{NetworkReadExt, NetworkReadSliceExt, NetworkWriteExt},
};
use puffkin_util::version::JavaMinecraftVersion;

use crate::legacy::{LegacyWriteExt, ids::clientbound::play};

eras! {
    pub enum CombatFormat {
        /// No combat packets.
        V1_7 = V_1_7_2,
        /// `COMBAT_EVENT` with an event, naming the opponent.
        V1_8 = V_1_8,
        /// A packet for each event.
        V1_17 = V_1_17,
        /// No opponent; same as 26.4.
        V1_20 = V_1_20,
    }
}

#[derive(Clone, Copy)]
enum CombatEvent {
    Enter = 0,
    End = 1,
    Death = 2,
}

/// The current version doesn't tell who the opponent is.
const NO_OPPONENT: i32 = -1;

fn event(
    event: CombatEvent,
    version: JavaMinecraftVersion,
    write: impl FnOnce(&mut Vec<u8>, CombatFormat) -> Option<()>,
) -> Option<(i32, Vec<u8>)> {
    let format = CombatFormat::of(version);
    let mut out = Vec::new();
    let packet = match format {
        CombatFormat::V1_7 => return None,
        CombatFormat::V1_8 => {
            out.write_var_int(&VarInt(event as i32)).ok()?;
            play::COMBAT_EVENT
        }
        CombatFormat::V1_17 | CombatFormat::V1_20 => match event {
            CombatEvent::Enter => play::PLAYER_COMBAT_ENTER,
            CombatEvent::End => play::PLAYER_COMBAT_END,
            CombatEvent::Death => play::PLAYER_COMBAT_KILL,
        },
    };
    write(&mut out, format)?;
    Some((packet.to_id(version), out))
}

/// `PLAYER_COMBAT_ENTER`.
pub fn enter_from_current(_: &[u8], version: JavaMinecraftVersion) -> Option<(i32, Vec<u8>)> {
    event(CombatEvent::Enter, version, |_, _| Some(()))
}

/// `PLAYER_COMBAT_END`: how long it took.
pub fn end_from_current(
    mut payload: &[u8],
    version: JavaMinecraftVersion,
) -> Option<(i32, Vec<u8>)> {
    let duration = payload.get_var_int().ok()?;
    event(CombatEvent::End, version, |out, format| {
        out.write_var_int(&duration).ok()?;
        if format < CombatFormat::V1_20 {
            out.write_i32_be(NO_OPPONENT).ok()?;
        }
        Some(())
    })
}

/// `PLAYER_COMBAT_KILL`: who died and the death message. It opens the death screen.
pub fn kill_from_current(
    mut payload: &[u8],
    version: JavaMinecraftVersion,
) -> Option<(i32, Vec<u8>)> {
    let player = payload.get_var_int().ok()?;
    let message = payload.get_component(&CURRENT_MC_VERSION).ok()?;
    event(CombatEvent::Death, version, |out, format| {
        out.write_var_int(&player).ok()?;
        if format < CombatFormat::V1_20 {
            out.write_i32_be(NO_OPPONENT).ok()?;
        }
        out.write_component_legacy(&message, &version).ok()
    })
}

#[cfg(test)]
mod tests {
    use puffkin_protocol::{ClientPacket, java::client::play::CCombatDeath};
    use puffkin_util::text::TextComponent;

    use super::*;

    #[test]
    fn the_death_message_is_json_before_1_20_3() {
        let mut current = Vec::new();
        CCombatDeath::new(VarInt(7), &TextComponent::text("Hi"))
            .write_packet_data(&mut current, &CURRENT_MC_VERSION)
            .unwrap();
        let translate = |version| kill_from_current(&current, version).unwrap();
        let json = b"\x04\"Hi\"";
        let opponent = [0xFF; 4];

        let version = JavaMinecraftVersion::V_1_12_2;
        let (id, payload) = translate(version);
        assert_eq!(id, play::COMBAT_EVENT.to_id(version));
        assert_eq!(payload, [&[2, 7], &opponent[..], json].concat());

        let (id, payload) = translate(JavaMinecraftVersion::V_1_19_4);
        let version = JavaMinecraftVersion::V_1_19_4;
        assert_eq!(id, play::PLAYER_COMBAT_KILL.to_id(version));
        assert_eq!(payload, [&[7], &opponent[..], json].concat());

        let (_, payload) = translate(JavaMinecraftVersion::V_1_20);
        assert_eq!(payload, [&[7], &json[..]].concat());
        assert_eq!(translate(JavaMinecraftVersion::V_1_21).1, current);
    }
}
