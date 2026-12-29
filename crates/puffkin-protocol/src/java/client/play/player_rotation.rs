use puffkin_data::packet::clientbound::play::PLAYER_ROTATION;
use puffkin_macros::java_packet;

use crate::{
    ClientPacket, ServerPacket,
    ser::{NetworkReadExt, NetworkWriteExt},
};
use puffkin_util::version::JavaMinecraftVersion;

#[java_packet(PLAYER_ROTATION)]
pub struct CPlayerRotation {
    pub yaw: f32,
    pub pitch: f32,
}

impl CPlayerRotation {
    #[must_use]
    pub const fn new(yaw: f32, pitch: f32) -> Self {
        Self { yaw, pitch }
    }
}

impl ClientPacket for CPlayerRotation {
    fn write_packet_data(
        &self,
        mut write: impl std::io::Write,
        version: &JavaMinecraftVersion,
    ) -> Result<(), crate::ser::WritingError> {
        write.write_f32_be(self.yaw)?;
        if *version >= JavaMinecraftVersion::V_1_21_9 {
            write.write_bool(false)?;
        }
        write.write_f32_be(self.pitch)?;
        if *version >= JavaMinecraftVersion::V_1_21_9 {
            write.write_bool(false)?;
        }
        Ok(())
    }
}

impl<'a> ServerPacket<'a> for CPlayerRotation {
    fn read(
        read: &mut &'a [u8],
        version: &JavaMinecraftVersion,
    ) -> Result<Self, crate::ReadingError> {
        let mut read_angle = || {
            let angle = read.get_f32_be()?;
            if *version >= JavaMinecraftVersion::V_1_21_9 {
                // Whether the angle is relative, which this packet never writes
                read.get_bool()?;
            }
            Ok::<_, crate::ReadingError>(angle)
        };
        Ok(Self {
            yaw: read_angle()?,
            pitch: read_angle()?,
        })
    }
}
