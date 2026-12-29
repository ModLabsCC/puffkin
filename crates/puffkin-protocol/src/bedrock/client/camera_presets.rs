// Verified for v2259

use puffkin_macros::packet;
use puffkin_util::math::{vector2::Vector2, vector3::Vector3};

use crate::serial::PacketWrite;

/// Sent by the server to say which cameras there are. An instruction names one by its index here.
#[derive(Clone, Debug, PartialEq, PacketWrite)]
#[packet(198)]
pub struct CCameraPresets {
    pub presets: Vec<CameraPreset>,
}

/// What an instruction leaves out comes from the preset, and then from the one it inherits from.
#[derive(Clone, Debug, Default, PartialEq, PacketWrite)]
pub struct CameraPreset {
    pub name: String,
    /// Empty for none.
    pub inherit_from: String,
    pub x: Option<f32>,
    pub y: Option<f32>,
    pub z: Option<f32>,
    pub pitch: Option<f32>,
    pub yaw: Option<f32>,
    pub rotation_speed: Option<f32>,
    pub snap_to_target: Option<bool>,
    pub horizontal_rotation_limit: Option<Vector2<f32>>,
    pub vertical_rotation_limit: Option<Vector2<f32>>,
    pub continue_targeting: Option<bool>,
    pub block_listening_radius: Option<f32>,
    pub view_offset: Option<Vector2<f32>>,
    pub entity_offset: Option<Vector3<f32>>,
    pub radius: Option<f32>,
    pub min_yaw_limit: Option<f32>,
    pub max_yaw_limit: Option<f32>,
    pub listener: Option<CameraListener>,
    pub player_effects: Option<bool>,
    /// The settings for it are not implemented, so it is always left out.
    pub aim_assist: Option<bool>,
    pub control_scheme: Option<u8>,
    pub apply_inherited_starting_rotation: bool,
    pub starting_rotation: Option<Vector2<f32>>,
}

/// Where the player hears from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PacketWrite)]
#[repr(u8)]
pub enum CameraListener {
    Camera,
    Player,
}

#[cfg(test)]
mod tests {
    use super::*;

    // Written by hand from Mojang's protocol documentation for 2259
    #[test]
    fn encodes_a_preset() {
        let mut encoded = Vec::new();
        CCameraPresets {
            presets: vec![CameraPreset {
                name: "a:b".to_owned(),
                yaw: Some(1.0),
                listener: Some(CameraListener::Player),
                player_effects: Some(true),
                ..CameraPreset::default()
            }],
        }
        .write(&mut encoded)
        .unwrap();
        #[rustfmt::skip]
        assert_eq!(encoded, [
            1,
            3, b'a', b':', b'b', 0,
            0, 0, 0,
            0, 1, 0, 0, 0x80, 0x3F,
            0, 0, 0, 0, 0,
            0, 0, 0, 0, 0, 0,
            1, 1,
            1, 1,
            0, 0,
            0,
            0,
        ]);
    }
}
