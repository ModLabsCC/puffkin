use crate::{
    codec::{var_int::VarInt, var_long::VarLong, var_ulong::VarULong},
    serial::{PacketRead, PacketWrite},
};
use puffkin_macros::packet;
use puffkin_util::math::vector3::Vector3;

/// Sent by the server to spawn a painting. `CAddActor` has no place for the motif, and a client
/// crashes as soon as it draws a painting without one that it knows.
#[derive(PacketRead, PacketWrite)]
#[packet(22)]
pub struct CAddPainting {
    /// Persistent unique entity ID of the painting.
    pub target_actor_id: VarLong,
    /// Runtime entity ID for the current session.
    pub target_runtime_id: VarULong,
    /// The middle of the canvas.
    pub position: Vector3<f32>,
    /// Where it faces: south, west, north and east are 0 to 3.
    pub direction: VarInt,
    /// The name of the motif in Bedrock Edition.
    pub motif: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Packet;

    #[test]
    fn a_painting_uses_the_wire_format_of_bedrock() {
        assert_eq!(<CAddPainting as Packet>::PACKET_ID, 22);
        let mut encoded = Vec::new();
        CAddPainting {
            target_actor_id: VarLong(5),
            target_runtime_id: VarULong(5),
            position: Vector3::new(1.0, 64.5, -2.0),
            direction: VarInt(3),
            motif: "Kebab".to_string(),
        }
        .write(&mut encoded)
        .unwrap();
        let mut expected = vec![10, 5];
        for at in [1.0f32, 64.5, -2.0] {
            expected.extend(at.to_le_bytes());
        }
        expected.extend([6, 5]);
        expected.extend(b"Kebab");
        assert_eq!(encoded, expected);
    }
}
