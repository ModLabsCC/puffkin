// Verified for v2259

use puffkin_macros::packet;
use puffkin_util::math::{vector2::Vector2, vector3::Vector3};

use crate::serial::PacketWrite;

/// Sent by the server to take the camera away from the player's eyes, or to give it back.
#[derive(Clone, Debug, Default, PartialEq, PacketWrite)]
#[packet(300)]
pub struct CCameraInstruction {
    pub set: Option<CameraSet>,
    /// Gives the camera back to the player.
    pub clear: Option<bool>,
    // The settings of these are not implemented, so they are always left out.
    pub fade: Option<bool>,
    pub target: Option<bool>,
    pub remove_target: Option<bool>,
    pub field_of_view: Option<bool>,
    pub spline: Option<bool>,
    pub attach_to_entity: Option<bool>,
    pub detach_from_entity: Option<bool>,
}

/// Uses one of the cameras from `CCameraPresets`.
#[derive(Clone, Debug, Default, PartialEq, PacketWrite)]
pub struct CameraSet {
    /// The index of the preset.
    pub preset: u32,
    /// Without it, the camera is there at once.
    pub ease: Option<CameraEase>,
    pub position: Option<Vector3<f32>>,
    /// Pitch and yaw.
    pub rotation: Option<Vector2<f32>>,
    /// What the camera looks at.
    pub facing: Option<Vector3<f32>>,
    pub view_offset: Option<Vector2<f32>>,
    pub entity_offset: Option<Vector3<f32>>,
    pub default: Option<bool>,
    pub remove_ignore_starting_values: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, PacketWrite)]
pub struct CameraEase {
    pub kind: CameraEaseKind,
    /// In seconds.
    pub time: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PacketWrite)]
#[repr(u8)]
pub enum CameraEaseKind {
    Linear,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode(instruction: &CCameraInstruction) -> Vec<u8> {
        let mut encoded = Vec::new();
        instruction.write(&mut encoded).unwrap();
        encoded
    }

    // Both written by hand from Mojang's protocol documentation for 2259
    #[test]
    fn encodes_a_place() {
        let encoded = encode(&CCameraInstruction {
            set: Some(CameraSet {
                ease: Some(CameraEase {
                    kind: CameraEaseKind::Linear,
                    time: 0.5,
                }),
                position: Some(Vector3::new(1.0, 2.0, -0.5)),
                rotation: Some(Vector2::new(-1.0, 2.0)),
                ..CameraSet::default()
            }),
            ..CCameraInstruction::default()
        });
        #[rustfmt::skip]
        assert_eq!(encoded, [
            1,
            0, 0, 0, 0,
            1, 0, 0, 0, 0, 0x3F,
            1, 0, 0, 0x80, 0x3F, 0, 0, 0, 0x40, 0, 0, 0, 0xBF,
            1, 0, 0, 0x80, 0xBF, 0, 0, 0, 0x40,
            0, 0, 0, 0,
            0,
            0, 0, 0, 0, 0, 0, 0, 0,
        ]);
    }

    #[test]
    fn encodes_the_end() {
        let encoded = encode(&CCameraInstruction {
            clear: Some(true),
            ..CCameraInstruction::default()
        });
        assert_eq!(encoded, [0, 1, 1, 0, 0, 0, 0, 0, 0, 0]);
    }
}
