//! What the generated code for packets needs to read and write their values.

use puffkin_data::packet::CURRENT_MC_VERSION;
use puffkin_protocol::{
    codec::{lp_vector_3d::LpVector3d, var_int::VarInt, var_long::VarLong},
    ser::{NetworkReadExt, NetworkReadSliceExt},
};
use puffkin_util::{
    identifier::Identifier,
    math::{position::BlockPos, vector3::Vector3},
    text::TextComponent,
};

/// A value in a packet that the server otherwise only writes.
pub trait PacketValue<'a>: Sized {
    fn read(payload: &mut &'a [u8]) -> Option<Self>;
}

pub fn read<'a, T: PacketValue<'a>>(payload: &mut &'a [u8]) -> Option<T> {
    T::read(payload)
}

macro_rules! packet_values {
    ($($value:ty => |$payload:ident| $read:expr;)+) => {
        $(impl<'a> PacketValue<'a> for $value {
            fn read($payload: &mut &'a [u8]) -> Option<Self> {
                $read.ok()
            }
        })+
    };
}

packet_values! {
    bool => |payload| payload.get_bool();
    u8 => |payload| payload.get_u8();
    i8 => |payload| payload.get_i8();
    i32 => |payload| payload.get_i32_be();
    i64 => |payload| payload.get_i64_be();
    f32 => |payload| payload.get_f32_be();
    f64 => |payload| payload.get_f64_be();
    VarInt => |payload| payload.get_var_int();
    VarLong => |payload| payload.get_var_long();
    uuid::Uuid => |payload| payload.get_uuid();
    BlockPos => |payload| payload.get_block_pos(&CURRENT_MC_VERSION);
    LpVector3d => |payload| Self::read(payload);
    TextComponent => |payload| payload.get_component_borrowed(&CURRENT_MC_VERSION);
    &'a str => |payload| payload.get_str_borrowed();
}

impl<'a> PacketValue<'a> for String {
    fn read(payload: &mut &'a [u8]) -> Option<Self> {
        read::<&str>(payload).map(str::to_owned)
    }
}

impl<'a> PacketValue<'a> for Identifier {
    fn read(payload: &mut &'a [u8]) -> Option<Self> {
        Self::try_from(read::<&str>(payload)?).ok()
    }
}

impl<'a> PacketValue<'a> for Vector3<f64> {
    fn read(payload: &mut &'a [u8]) -> Option<Self> {
        Some(Self::new(read(payload)?, read(payload)?, read(payload)?))
    }
}

/// Bytes without a length fill the rest of the packet.
impl<'a> PacketValue<'a> for &'a [u8] {
    fn read(payload: &mut &'a [u8]) -> Option<Self> {
        Some(std::mem::take(payload))
    }
}

impl<'a, T: PacketValue<'a>> PacketValue<'a> for Option<T> {
    fn read(payload: &mut &'a [u8]) -> Option<Self> {
        if read(payload)? {
            T::read(payload).map(Some)
        } else {
            Some(None)
        }
    }
}

impl<'a, T: PacketValue<'a>> PacketValue<'a> for Vec<T> {
    fn read(payload: &mut &'a [u8]) -> Option<Self> {
        let count = usize::try_from(payload.get_var_int().ok()?.0).ok()?;
        (0..count).map(|_| T::read(payload)).collect()
    }
}

/// The text of a packet that a plugin has, which is JSON if it comes from the server.
pub fn from_wit_text(text: &str) -> TextComponent {
    (text.starts_with(['{', '[', '"']))
        .then(|| serde_json::from_str(text).ok())
        .flatten()
        .unwrap_or_else(|| TextComponent::text(text.to_owned()))
}

#[cfg(test)]
mod tests {
    use bytes::Bytes;
    use puffkin_core::net::{bedrock::split_raw_packet, java::split_packet};

    use super::*;
    use crate::generated_packets as packets;

    /// Reads every packet that was written and writes it again. If the two had another order of
    /// fields, that would swap values, which are all different.
    fn assert_all_stay_the_same<P: std::fmt::Debug>(
        samples: &[P],
        write: impl Fn(&P) -> Option<Bytes>,
        read: impl Fn(&Bytes) -> Option<P>,
    ) {
        assert!(!samples.is_empty());
        for sample in samples {
            let written = write(sample).unwrap_or_else(|| panic!("cannot write {sample:?}"));
            let packet = read(&written).unwrap_or_else(|| panic!("cannot read {sample:?}"));
            assert_eq!(
                write(&packet),
                Some(written),
                "{sample:?} became {packet:?}"
            );
        }
    }

    #[test]
    fn plugins_can_read_and_write_all_packets_with_a_type() {
        let version = CURRENT_MC_VERSION;
        assert_all_stay_the_same(
            &packets::java_clientbound_samples(),
            |packet| packets::serialize_java_packet(packet, version),
            |bytes| {
                let (id, payload) = split_packet(bytes)?;
                packets::deserialize_java_clientbound_packet(id, &payload, version)
            },
        );
        assert_all_stay_the_same(
            &packets::java_serverbound_samples(),
            |packet| packets::serialize_java_serverbound_packet(packet, version),
            |bytes| {
                let (id, payload) = split_packet(bytes)?;
                let state = puffkin_protocol::ConnectionState::Play;
                packets::deserialize_java_serverbound_packet(state, id, &payload, version)
            },
        );
        assert_all_stay_the_same(
            &packets::bedrock_clientbound_samples(),
            packets::serialize_bedrock_packet,
            |bytes| {
                let (id, payload) = split_raw_packet(bytes)?;
                packets::deserialize_bedrock_clientbound_packet(i32::from(id), &payload)
            },
        );
        assert_all_stay_the_same(
            &packets::bedrock_serverbound_samples(),
            packets::serialize_bedrock_serverbound_packet,
            |bytes| {
                let (id, payload) = split_raw_packet(bytes)?;
                packets::deserialize_bedrock_serverbound_packet(i32::from(id), &payload)
            },
        );
    }

    #[test]
    fn a_text_of_a_packet_can_be_json_or_plain() {
        let plain = TextComponent::text("Hello");
        for text in ["Hello", r#"{"text":"Hello"}"#, r#""Hello""#] {
            assert_eq!(from_wit_text(text), plain, "{text}");
        }
        assert_eq!(from_wit_text("[Hello"), TextComponent::text("[Hello"));
    }
}
