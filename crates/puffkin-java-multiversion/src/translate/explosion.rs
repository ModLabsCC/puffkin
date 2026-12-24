//! Explosions: EXPLODE.

use pumpkin_data::{particle::Particle, sound::Sound};
use pumpkin_protocol::{
    IdOr, VarInt,
    ser::{NetworkReadExt, NetworkWriteExt},
};
use pumpkin_util::version::JavaMinecraftVersion;

use crate::translate::{
    particle::write_particle,
    sound::{client_sound, read_sound, silent},
};

eras! {
    pub enum ExplosionFormat {
        /// `f32` center, destroyed blocks after an `i32` count and knockback. The client picks
        /// the particle and the sound.
        V1_7 = V_1_7_2,
        /// `VarInt` block count.
        V1_17 = V_1_17,
        /// `f64` center.
        V1_19_3 = V_1_19_3,
        /// Adds the block interaction, two particles and a sound name.
        V1_20_3 = V_1_20_3,
        /// A sound holder instead of the name.
        V1_20_5 = V_1_20_5,
        /// Center, optional knockback, one particle and the sound.
        V1_21_2 = V_1_21_2,
        /// Adds radius, block count and block particles.
        V1_21_9 = V_1_21_9,
        /// Adds the play sound flag.
        V26_3 = V_26_3,
    }
}

/// `Explosion.BlockInteraction.DESTROY`, with which the client shows the larger particle.
const DESTROY_BLOCKS: i32 = 1;

/// EXPLODE. Since 26.4 particle and sound are optional and the knockback is entity motion. Older
/// clients always show and play them, so they get the vanilla explosion particle and an empty
/// sound instead. The blocks an explosion destroys arrive as block updates.
pub fn explode_from_current(mut payload: &[u8], version: JavaMinecraftVersion) -> Option<Vec<u8>> {
    let format = ExplosionFormat::of(version);
    let read = &mut payload;
    let mut out = Vec::new();
    for _ in 0..3 {
        let coordinate = read.get_f64_be().ok()?;
        if format >= ExplosionFormat::V1_19_3 {
            out.write_f64_be(coordinate).ok()?;
        } else {
            out.write_f32_be(coordinate as f32).ok()?;
        }
    }
    let radius = read.get_f32_be().ok()?;
    let block_count = read.get_i32_be().ok()?;
    if !(ExplosionFormat::V1_21_2..ExplosionFormat::V1_21_9).contains(&format) {
        out.write_f32_be(radius).ok()?;
    }
    if format >= ExplosionFormat::V1_21_9 {
        out.write_i32_be(block_count).ok()?;
    }
    if format >= ExplosionFormat::V1_21_2 {
        out.write_bool(false).ok()?; // No knockback
    } else {
        // No destroyed blocks
        if format >= ExplosionFormat::V1_17 {
            out.write_var_int(&VarInt(0)).ok()?;
        } else {
            out.write_i32_be(0).ok()?;
        }
        for _ in 0..3 {
            out.write_f32_be(0.0).ok()?; // No knockback
        }
    }
    if format < ExplosionFormat::V1_20_3 {
        return Some(out);
    }

    let mut particle = Vec::new();
    if read.get_bool().ok()? {
        write_particle(read, version, &mut particle)?;
    } else {
        let mut explosion = Vec::new();
        explosion
            .write_var_int(&VarInt(i32::from(Particle::Explosion.to_id())))
            .ok()?;
        write_particle(&mut explosion.as_slice(), version, &mut particle)?;
    }
    if format < ExplosionFormat::V1_21_2 {
        out.write_var_int(&VarInt(DESTROY_BLOCKS)).ok()?;
        // For small explosions
        out.extend_from_slice(&particle);
    }
    out.extend_from_slice(&particle);

    let play_sound = read.get_bool().ok()?;
    let write_event = |out: &mut Vec<u8>, name: &str, range: Option<f32>| {
        out.write_string(name).ok()?;
        out.write_option(&range, |w, range| w.write_f32_be(*range))
            .ok()
    };
    // The name has to be known here, a remapped id is the client's.
    let sound = if !play_sound {
        silent()
    } else if format < ExplosionFormat::V1_20_5 {
        read_sound(read)?
    } else {
        client_sound(read_sound(read)?, version).unwrap_or_else(silent)
    };
    match sound {
        IdOr::Id(id) if format < ExplosionFormat::V1_20_5 => {
            write_event(&mut out, Sound::NAMES.get(usize::from(id))?, None)?;
        }
        IdOr::Id(id) => out.write_var_int(&VarInt(i32::from(id) + 1)).ok()?,
        IdOr::Value(event) => {
            if format >= ExplosionFormat::V1_20_5 {
                out.write_var_int(&VarInt(0)).ok()?;
            }
            write_event(&mut out, &event.sound_name, event.range)?;
        }
    }
    if format < ExplosionFormat::V1_21_9 {
        return Some(out);
    }

    let block_particles = read.get_var_int().ok()?;
    out.write_var_int(&block_particles).ok()?;
    for _ in 0..block_particles.0 {
        write_particle(read, version, &mut out)?;
        out.write_f32_be(read.get_f32_be().ok()?).ok()?; // Scaling
        out.write_f32_be(read.get_f32_be().ok()?).ok()?; // Speed
        out.write_var_int(&read.get_var_int().ok()?).ok()?; // Weight
    }
    if format == ExplosionFormat::V26_3 {
        out.write_bool(play_sound).ok()?;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use pumpkin_protocol::{ClientPacket, java::client::play::CExplosion};
    use pumpkin_util::math::vector3::Vector3;

    use crate::remap::{
        particle_id_remap::remap_particle_id_for_version,
        sound_id_remap::remap_sound_id_for_version,
    };

    use super::*;

    fn explosion(version: JavaMinecraftVersion) -> Vec<u8> {
        let packet = CExplosion::new(
            Vector3::new(1.0, 2.0, 3.0),
            4.0,
            12,
            None,
            VarInt(i32::from(Particle::ExplosionEmitter.to_id())),
            IdOr::Id(Sound::EntityGenericExplode as u16),
        );
        let mut current = Vec::new();
        packet
            .write_packet_data(&mut current, &pumpkin_data::packet::CURRENT_MC_VERSION)
            .unwrap();
        explode_from_current(&current, version).unwrap()
    }

    fn particle(version: JavaMinecraftVersion) -> u8 {
        remap_particle_id_for_version(Particle::ExplosionEmitter.to_id(), version) as u8
    }

    fn sound(version: JavaMinecraftVersion) -> Vec<u8> {
        let id = remap_sound_id_for_version(Sound::EntityGenericExplode as u16, version);
        let mut out = Vec::new();
        out.write_var_int(&VarInt(i32::from(id) + 1)).unwrap();
        out
    }

    fn floats(values: &[f32]) -> Vec<u8> {
        values
            .iter()
            .flat_map(|value| value.to_be_bytes())
            .collect()
    }

    fn doubles(values: &[f64]) -> Vec<u8> {
        values
            .iter()
            .flat_map(|value| value.to_be_bytes())
            .collect()
    }

    /// Ends with the knockback, without a byte the client would not read.
    #[test]
    fn explosions_before_1_20_3_have_no_effects() {
        let mut expected = floats(&[1.0, 2.0, 3.0, 4.0]);
        expected.extend(0i32.to_be_bytes());
        expected.extend(floats(&[0.0; 3]));
        assert_eq!(explosion(JavaMinecraftVersion::V_1_16_4), expected);

        let mut expected = doubles(&[1.0, 2.0, 3.0]);
        expected.extend(floats(&[4.0]));
        expected.push(0);
        expected.extend(floats(&[0.0; 3]));
        assert_eq!(explosion(JavaMinecraftVersion::V_1_20), expected);
    }

    #[test]
    fn the_sound_is_a_name_until_1_20_5() {
        let start = |version| {
            let mut expected = doubles(&[1.0, 2.0, 3.0]);
            expected.extend(floats(&[4.0]));
            expected.push(0);
            expected.extend(floats(&[0.0; 3]));
            expected.extend([1, particle(version), particle(version)]);
            expected
        };
        let version = JavaMinecraftVersion::V_1_20_3;
        let mut expected = start(version);
        let name = b"entity.generic.explode";
        expected.push(name.len() as u8);
        expected.extend(name);
        expected.push(0);
        assert_eq!(explosion(version), expected);

        let version = JavaMinecraftVersion::V_1_21;
        let mut expected = start(version);
        expected.extend(sound(version));
        assert_eq!(explosion(version), expected);
    }

    #[test]
    fn explosions_since_1_21_2_have_one_particle() {
        let version = JavaMinecraftVersion::V_1_21_4;
        let mut expected = doubles(&[1.0, 2.0, 3.0]);
        expected.extend([0, particle(version)]);
        expected.extend(sound(version));
        assert_eq!(explosion(version), expected);

        let version = JavaMinecraftVersion::V_1_21_11;
        let mut expected = doubles(&[1.0, 2.0, 3.0]);
        expected.extend(floats(&[4.0]));
        expected.extend(12i32.to_be_bytes());
        expected.extend([0, particle(version)]);
        expected.extend(sound(version));
        expected.push(0);
        assert_eq!(explosion(version), expected);
    }
}
