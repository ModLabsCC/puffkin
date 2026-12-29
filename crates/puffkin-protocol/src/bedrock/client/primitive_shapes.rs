// Verified for v2259

use std::io::{Error, ErrorKind, Read, Write};

use puffkin_macros::packet;
use puffkin_util::math::vector3::Vector3;

use crate::{
    codec::{var_int::VarInt, var_long::VarLong, var_uint::VarUInt, var_ulong::VarULong},
    serial::{PacketRead, PacketWrite},
};

/// Sent by the server to show, change or remove shapes that only exist on the client.
#[derive(Clone, Debug, PartialEq, PacketRead, PacketWrite)]
#[packet(328)]
pub struct CPrimitiveShapes {
    pub shapes: Vec<PrimitiveShape>,
}

/// A shape. One with the id of an existing shape replaces it.
#[derive(Clone, Debug, Default, PartialEq, PacketRead, PacketWrite)]
pub struct PrimitiveShape {
    pub network_id: VarULong,
    /// `None` removes the shape.
    pub shape_type: Option<PrimitiveShapeType>,
    /// Relative to the feet of the actor in `attached_to`.
    pub location: Option<Vector3<f32>>,
    pub scale: Option<f32>,
    /// Pitch, yaw and roll.
    pub rotation: Option<Vector3<f32>>,
    /// In seconds. The shape stays without it.
    pub total_time_left: Option<f32>,
    pub maximum_render_distance: Option<f32>,
    /// ARGB.
    pub color: Option<i32>,
    pub dimension: Option<VarInt>,
    /// Unique id of the actor that the shape moves with.
    pub attached_to: Option<VarLong>,
    pub payload: PrimitiveShapePayload,
}

impl PrimitiveShape {
    /// Removes the shape with this id.
    #[must_use]
    pub fn removal(network_id: u64) -> Self {
        Self {
            network_id: VarULong(network_id),
            ..Self::default()
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PacketRead, PacketWrite)]
#[repr(u8)]
pub enum PrimitiveShapeType {
    Text = 4,
}

/// What only one type of shape has.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum PrimitiveShapePayload {
    #[default]
    None,
    Text(TextShape),
}

impl PacketWrite for PrimitiveShapePayload {
    fn write<W: Write>(&self, writer: &mut W) -> Result<(), Error> {
        match self {
            Self::None => VarUInt(0).write(writer),
            Self::Text(text) => {
                VarUInt(2).write(writer)?;
                text.write(writer)
            }
        }
    }
}

impl PacketRead for PrimitiveShapePayload {
    fn read<R: Read>(reader: &mut R) -> Result<Self, Error> {
        match VarUInt::read(reader)?.0 {
            0 => Ok(Self::None),
            2 => Ok(Self::Text(TextShape::read(reader)?)),
            _ => Err(Error::new(ErrorKind::InvalidData, "Unknown shape payload")),
        }
    }
}

#[derive(Clone, Debug, PartialEq, PacketRead, PacketWrite)]
pub struct TextShape {
    pub text: String,
    /// Without it, the text turns to the player.
    pub use_rotation: bool,
    /// ARGB.
    pub background_color: Option<i32>,
    pub line_gap_height: f32,
    /// Whether blocks hide the text.
    pub depth_test: bool,
    pub show_backface: bool,
    pub show_text_backface: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode(shape: PrimitiveShape) -> Vec<u8> {
        let mut encoded = Vec::new();
        CPrimitiveShapes {
            shapes: vec![shape],
        }
        .write(&mut encoded)
        .unwrap();
        encoded
    }

    // Written by hand from Mojang's protocol documentation for 2259
    #[test]
    fn encodes_a_text_shape() {
        let encoded = encode(PrimitiveShape {
            network_id: VarULong(300),
            shape_type: Some(PrimitiveShapeType::Text),
            location: Some(Vector3::new(1.0, 2.0, -0.5)),
            scale: Some(1.0),
            rotation: None,
            total_time_left: None,
            maximum_render_distance: Some(64.0),
            color: Some(0x80FF_0010u32 as i32),
            dimension: None,
            attached_to: Some(VarLong(300)),
            payload: PrimitiveShapePayload::Text(TextShape {
                text: "Hi".to_owned(),
                use_rotation: true,
                background_color: Some(0x4000_0000),
                line_gap_height: 0.0,
                depth_test: true,
                show_backface: false,
                show_text_backface: false,
            }),
        });
        #[rustfmt::skip]
        assert_eq!(encoded, [
            1, 0xAC, 0x02,
            1, 4,
            1, 0, 0, 0x80, 0x3F, 0, 0, 0, 0x40, 0, 0, 0, 0xBF,
            1, 0, 0, 0x80, 0x3F,
            0, 0,
            1, 0, 0, 0x80, 0x42,
            1, 0x10, 0, 0xFF, 0x80,
            0,
            1, 0xD8, 0x04,
            2,
            2, b'H', b'i',
            1,
            1, 0, 0, 0, 0x40,
            0, 0, 0, 0,
            1, 0, 0,
        ]);
    }

    #[test]
    fn a_removed_shape_only_has_its_id() {
        let encoded = encode(PrimitiveShape::removal(7));
        assert_eq!(encoded, [1, 7, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    }
}
