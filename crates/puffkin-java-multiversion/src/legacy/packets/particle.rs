//! Encodings from 1.13 to 26.2 from `puffkin-protocol`'s `java/client/play/particle.rs`.

use crate::legacy::LegacyWrite;
use puffkin_protocol::java::client::play::CParticle;
use puffkin_protocol::{
    VarInt,
    ser::{NetworkWriteExt, WritingError},
};
use puffkin_util::version::JavaMinecraftVersion;
use std::io::Write;

impl LegacyWrite for CParticle<'_> {
    fn write_legacy(
        &self,
        write: impl Write,
        version: &JavaMinecraftVersion,
    ) -> Result<(), WritingError> {
        let mut write = write;

        if *version < JavaMinecraftVersion::V_1_20_5 {
            if *version >= JavaMinecraftVersion::V_1_19 {
                write.write_var_int(&self.particle_id)?;
            } else {
                write.write_i32_be(self.particle_id.0)?;
            }
        } else if *version >= JavaMinecraftVersion::V_26_3 {
            // The particle moved back to the front of the packet in 26.3
            write.write_var_int(&self.particle_id)?;
            write.write_slice(self.data)?;
        }

        write.write_bool(self.force_spawn)?;
        if *version >= JavaMinecraftVersion::V_1_21_4 {
            write.write_bool(self.important)?;
        }

        if *version >= JavaMinecraftVersion::V_1_15 {
            write.write_f64_be(self.position.x)?;
            write.write_f64_be(self.position.y)?;
            write.write_f64_be(self.position.z)?;
        } else {
            write.write_f32_be(self.position.x as f32)?;
            write.write_f32_be(self.position.y as f32)?;
            write.write_f32_be(self.position.z as f32)?;
        }

        write.write_f32_be(self.offset.x)?;
        write.write_f32_be(self.offset.y)?;
        write.write_f32_be(self.offset.z)?;

        write.write_f32_be(self.max_speed.x)?;
        if *version >= JavaMinecraftVersion::V_26_3 {
            // Since 26.3 the speed is set per axis and the count is a var int, followed by the
            // randomization type.
            write.write_f32_be(self.max_speed.y)?;
            write.write_f32_be(self.max_speed.z)?;
            write.write_var_int(&VarInt(self.particle_count))?;
            write.write_var_int(&VarInt(self.randomization as i32))?;
            return Ok(());
        }
        write.write_i32_be(self.particle_count)?;

        if *version >= JavaMinecraftVersion::V_1_20_5 {
            write.write_var_int(&self.particle_id)?;
        }
        write.write_slice(self.data)?;

        Ok(())
    }
}
