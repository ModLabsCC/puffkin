//! World border: one packet per change since 1.17, actions of a single packet before.

use puffkin_protocol::{
    VarInt,
    codec::var_long::VarLong,
    ser::{NetworkReadExt, NetworkWriteExt},
};
use puffkin_util::version::JavaMinecraftVersion;

use crate::legacy::ids::{PacketId, clientbound::play};

eras! {
    pub enum BorderFormat {
        /// No world border.
        V1_7 = V_1_7_2,
        /// `WORLD_BORDER` with an action, resize time in milliseconds.
        V1_8 = V_1_8,
        /// A packet for each change.
        V1_17 = V_1_17,
        /// Resize time in ticks; same as 26.4.
        V1_21_11 = V_1_21_11,
    }
}

const MILLIS_PER_TICK: i64 = 50;

/// The border packets with their action before 1.17.
const PACKETS: [(PacketId, i32); 6] = [
    (play::SET_BORDER_SIZE, 0),
    (play::SET_BORDER_LERP_SIZE, 1),
    (play::SET_BORDER_CENTER, 2),
    (play::INITIALIZE_BORDER, 3),
    (play::SET_BORDER_WARNING_DELAY, 4),
    (play::SET_BORDER_WARNING_DISTANCE, 5),
];

/// Bytes before the resize time, for the packets that have one.
const fn resize_time_offset(current_id: i32) -> Option<usize> {
    const DOUBLE: usize = size_of::<f64>();
    match current_id {
        id if id == play::SET_BORDER_LERP_SIZE.current() => Some(2 * DOUBLE),
        id if id == play::INITIALIZE_BORDER.current() => Some(4 * DOUBLE),
        _ => None,
    }
}

#[must_use]
pub fn is_border_packet(current_id: i32) -> bool {
    PACKETS.iter().any(|(row, _)| row.current() == current_id)
}

/// Any border packet, `None` if the client has no border.
pub fn border_from_current(
    current_id: i32,
    payload: &[u8],
    version: JavaMinecraftVersion,
) -> Option<(i32, Vec<u8>)> {
    let (packet, action) = PACKETS
        .iter()
        .find(|(row, _)| row.current() == current_id)?;
    let format = BorderFormat::of(version);
    let mut out = Vec::with_capacity(payload.len() + VarLong::MAX_SIZE.get());
    let id = match format {
        BorderFormat::V1_7 => return None,
        BorderFormat::V1_8 => {
            out.write_var_int(&VarInt(*action)).ok()?;
            play::WORLD_BORDER.to_id(version)
        }
        BorderFormat::V1_17 | BorderFormat::V1_21_11 => packet.to_id(version),
    };
    let time_offset = resize_time_offset(current_id).filter(|_| format < BorderFormat::V1_21_11);
    if let Some(offset) = time_offset {
        let (sizes, mut rest) = payload.split_at_checked(offset)?;
        let ticks = rest.get_var_long().ok()?.0;
        out.extend_from_slice(sizes);
        out.write_var_long(&VarLong(ticks.saturating_mul(MILLIS_PER_TICK)))
            .ok()?;
        out.extend_from_slice(rest);
    } else {
        out.extend_from_slice(payload);
    }
    Some((id, out))
}

#[cfg(test)]
mod tests {
    use puffkin_data::packet::CURRENT_MC_VERSION;
    use puffkin_protocol::{ClientPacket, java::client::play::CSetBorderLerpSize};

    use super::*;

    #[test]
    fn resizing_takes_milliseconds_before_1_21_11() {
        let mut current = Vec::new();
        CSetBorderLerpSize::new(10.0, 20.0, VarLong(20))
            .write_packet_data(&mut current, &CURRENT_MC_VERSION)
            .unwrap();
        let translate = |version| {
            border_from_current(play::SET_BORDER_LERP_SIZE.current(), &current, version).unwrap()
        };

        let mut expected = [10f64.to_be_bytes(), 20f64.to_be_bytes()].concat();
        let sizes = expected.clone();
        expected.push(20);
        assert_eq!(translate(JavaMinecraftVersion::V_1_21_11).1, expected);

        // 1000 ms
        let millis = [&sizes[..], &[0xE8, 0x07]].concat();
        assert_eq!(translate(JavaMinecraftVersion::V_1_21_9).1, millis);

        let version = JavaMinecraftVersion::V_1_16_4;
        let (id, payload) = translate(version);
        assert_eq!(id, play::WORLD_BORDER.to_id(version));
        assert_eq!(payload, [&[1], &millis[..]].concat());
    }
}
