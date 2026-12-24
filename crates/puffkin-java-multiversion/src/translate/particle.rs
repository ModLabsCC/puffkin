//! Particles: id and options, `LEVEL_PARTICLES`.

use pumpkin_data::{
    game_event::PositionSourceType,
    packet::CURRENT_MC_VERSION,
    particle::{Particle, ParticleField},
};
use pumpkin_protocol::{
    VarInt,
    codec::item_stack_seralizer::ItemStackSerializer,
    java::client::play::{CParticle, read_particle_options},
    ser::{NetworkReadExt, NetworkReadSliceExt, NetworkWriteExt},
};
use pumpkin_util::{math::vector3::Vector3, version::JavaMinecraftVersion};

use crate::remap::particle_id_remap::remap_particle_id_for_version;
use crate::translate::{
    block::remap_state,
    entity_data::entity_block_state,
    item::{damaged_item_id, write_nested_item},
};

eras! {
    pub enum ParticleFormat {
        /// Numbers, names in 1.7, with the numbers of an item or block. See [`NumberedParticle`].
        V1_7 = V_1_7_2,
        /// Dust colors are three floats; dust color transitions are plain dust.
        V1_13 = V_1_13,
        /// Dust color transitions, with the scale between the colors.
        V1_17 = V_1_17,
        /// Block markers, barriers before.
        V1_18 = V_1_18,
        /// Sculk charge and shriek, ambient entity effects before. Vibrations lost their origin.
        V1_19 = V_1_19,
        /// Vibration targets have a number, a name before.
        V1_20_3 = V_1_20_3,
        /// Dust color transitions end with the scale, entity effects gained a color.
        V1_20_5 = V_1_20_5,
        /// Dust colors are packed RGB ints. Trails, entity effects before.
        V1_21_2 = V_1_21_2,
        /// Trails gained a duration.
        V1_21_4 = V_1_21_4,
        /// Tinted leaves, composter before.
        V1_21_5 = V_1_21_5,
        /// Effect, instant effect, dragon breath and flash gained options.
        V1_21_9 = V_1_21_9,
        /// Geysers, clouds before.
        V26_2 = V_26_2,
        /// Orange and yellow poplar leaves, tinted leaves before.
        V26_3 = V_26_3,
        /// Bubble columns gained options.
        V26_4 = V_26_4,
    }
}

/// Colors of the tinted leaves shown for poplar leaves, as in `ViaBackwards` 26.3 -> 26.2.
const ORANGE_POPLAR_LEAVES_COLOR: u32 = 0xFFDB_7A2A;
const YELLOW_POPLAR_LEAVES_COLOR: u32 = 0xFFE5_C13A;

/// First era in which the client's particle for `particle` takes its options.
const fn options_since(particle: Particle) -> ParticleFormat {
    match particle {
        Particle::BlockMarker => ParticleFormat::V1_18,
        Particle::SculkCharge | Particle::Shriek => ParticleFormat::V1_19,
        Particle::EntityEffect | Particle::Trail => ParticleFormat::V1_20_5,
        Particle::TintedLeaves => ParticleFormat::V1_21_5,
        Particle::Effect | Particle::InstantEffect | Particle::DragonBreath | Particle::Flash => {
            ParticleFormat::V1_21_9
        }
        Particle::Geyser | Particle::GeyserBase | Particle::GeyserPoof | Particle::GeyserPlume => {
            ParticleFormat::V26_2
        }
        Particle::BubbleColumnUp | Particle::CurrentDown => ParticleFormat::V26_4,
        _ => ParticleFormat::V1_13,
    }
}

/// Packed RGB as the three floats of older dust particles.
fn write_rgb_floats(color: i32, out: &mut Vec<u8>) -> Option<()> {
    for shift in [16, 8, 0] {
        out.write_f32_be(((color >> shift) & 0xFF) as f32 / 255.0)
            .ok()?;
    }
    Some(())
}

/// A particle before 1.13.
pub struct NumberedParticle {
    pub id: u16,
    /// The item and its damage, or the block.
    pub arguments: [i32; 2],
}

impl NumberedParticle {
    const POOF: u16 = 0;
    const FIREWORK: u16 = 3;
    const CRIT: u16 = 9;
    const WITCH: u16 = 17;
    const ITEM: u16 = 36;
    const BLOCK: u16 = 37;
    const BLOCK_DUST: u16 = 38;
    const RAIN: u16 = 39;
    /// Since 1.9, as everything after it.
    const DRAGON_BREATH: u16 = 42;
    const END_ROD: u16 = 43;
    const DAMAGE_INDICATOR: u16 = 44;
    const SWEEP_ATTACK: u16 = 45;
    /// Since 1.10.
    const FALLING_DUST: u16 = 46;
    /// Since 1.11.
    const TOTEM: u16 = 47;
    const SPIT: u16 = 48;

    /// Numbers of 1.12 by the id in 1.13.
    const BY_1_13_ID: [u16; 50] = [
        16, 20, 35, 37, 4, 29, 9, 44, 42, 19, 18, 30, 13, 41, 10, 25, 43, 15, 2, 1, 46, 3, 6, 26,
        21, 34, 14, 36, 33, 31, 12, 27, 22, 23, 0, 24, 39, 11, 48, 12, 45, 47, 7, 5, 17, 4, 4, 4,
        18, 18,
    ];

    /// Names in 1.7 by number. Items and blocks have their numbers at the end.
    const NAMES: [&str; 40] = [
        "explode",
        "largeexplode",
        "hugeexplosion",
        "fireworksSpark",
        "bubble",
        "splash",
        "wake",
        "suspended",
        "depthsuspend",
        "crit",
        "magicCrit",
        "smoke",
        "largesmoke",
        "spell",
        "instantSpell",
        "mobSpell",
        "mobSpellAmbient",
        "witchMagic",
        "dripWater",
        "dripLava",
        "angryVillager",
        "happyVillager",
        "townaura",
        "note",
        "portal",
        "enchantmenttable",
        "flame",
        "lava",
        "footstep",
        "cloud",
        "reddust",
        "snowballpoof",
        "snowshovel",
        "slime",
        "heart",
        // Barriers are new in 1.8
        "",
        "iconcrack",
        "blockcrack",
        "blockdust",
        "splash",
    ];

    fn for_version(id_in_1_13: u16, version: JavaMinecraftVersion) -> Option<u16> {
        let id = *Self::BY_1_13_ID.get(usize::from(id_in_1_13))?;
        Some(match id {
            Self::FALLING_DUST if version < JavaMinecraftVersion::V_1_10 => Self::BLOCK_DUST,
            Self::TOTEM if version < JavaMinecraftVersion::V_1_11 => Self::WITCH,
            Self::SPIT if version < JavaMinecraftVersion::V_1_11 => Self::POOF,
            Self::DRAGON_BREATH if version < JavaMinecraftVersion::V_1_9 => Self::WITCH,
            Self::END_ROD if version < JavaMinecraftVersion::V_1_9 => Self::FIREWORK,
            Self::DAMAGE_INDICATOR | Self::SWEEP_ATTACK
                if version < JavaMinecraftVersion::V_1_9 =>
            {
                Self::CRIT
            }
            id => id,
        })
    }

    fn arguments(&self) -> &[i32] {
        match self.id {
            Self::ITEM => &self.arguments,
            Self::BLOCK | Self::BLOCK_DUST | Self::FALLING_DUST => &self.arguments[..1],
            _ => &[],
        }
    }

    /// The name in 1.7, `None` for a particle it lacks.
    fn name(&self) -> Option<String> {
        const _: () = assert!(NumberedParticle::NAMES.len() == NumberedParticle::RAIN as usize + 1);

        let name = Self::NAMES.get(usize::from(self.id))?;
        let [first, second] = self.arguments;
        match self.id {
            Self::ITEM => Some(format!("{name}_{first}_{second}")),
            Self::BLOCK | Self::BLOCK_DUST => {
                Some(format!("{name}_{}_{}", first & 0xFFF, first >> 12))
            }
            _ => (!name.is_empty()).then(|| (*name).to_string()),
        }
    }
}

/// Reads one 26.4 particle for a client before 1.13.
pub fn read_numbered_particle(
    read: &mut &[u8],
    version: JavaMinecraftVersion,
) -> Option<NumberedParticle> {
    let id = read.get_var_int().ok()?;
    let particle = Particle::from_id(u16::try_from(id.0).ok()?)?;
    let mut options = read_particle_options(id, read).ok()?;
    let arguments = if particle == Particle::Item {
        let stack =
            ItemStackSerializer::read_template_with_version(&mut options, &CURRENT_MC_VERSION);
        let (item, damage) = damaged_item_id(stack.ok()?.to_stack().item.id, version)?;
        [item.into(), damage.into()]
    } else if particle.option_fields() == [ParticleField::BlockState] {
        let state = options.get_var_int().ok()?.0 as u32;
        [entity_block_state(state, version) as i32, 0]
    } else {
        [0, 0]
    };
    let id_in_1_13 = remap_particle_id_for_version(particle.to_id(), version);
    Some(NumberedParticle {
        id: NumberedParticle::for_version(id_in_1_13, version)?,
        arguments,
    })
}

/// Reads one 26.4 particle and writes it for `version`.
pub fn write_particle(
    read: &mut &[u8],
    version: JavaMinecraftVersion,
    out: &mut Vec<u8>,
) -> Option<()> {
    let format = ParticleFormat::of(version);
    if format == ParticleFormat::V1_7 {
        return None;
    }
    let id = read.get_var_int().ok()?;
    let particle = Particle::from_id(u16::try_from(id.0).ok()?)?;
    let options = read_particle_options(id, read).ok()?;
    // Only this one has a replacement
    let shown = match particle {
        Particle::GeyserBase | Particle::GeyserPoof | Particle::GeyserPlume
            if format < ParticleFormat::V26_2 =>
        {
            Particle::Geyser
        }
        particle => particle,
    };
    out.write_var_int(&VarInt(i32::from(remap_particle_id_for_version(
        shown.to_id(),
        version,
    ))))
    .ok()?;
    write_options(particle, options, version, out)
}

fn write_options(
    particle: Particle,
    mut options: &[u8],
    version: JavaMinecraftVersion,
    out: &mut Vec<u8>,
) -> Option<()> {
    let format = ParticleFormat::of(version);
    if format < options_since(particle) {
        return Some(());
    }
    let read = &mut options;
    match particle {
        Particle::Dust if format < ParticleFormat::V1_21_2 => {
            write_rgb_floats(read.get_i32_be().ok()?, out)?;
        }
        Particle::DustColorTransition if format < ParticleFormat::V1_21_2 => {
            let from = read.get_i32_be().ok()?;
            let to = read.get_i32_be().ok()?;
            write_rgb_floats(from, out)?;
            if format < ParticleFormat::V1_20_5 {
                out.write_f32_be(read.get_f32_be().ok()?).ok()?;
            }
            // Plain dust before 1.17
            if format >= ParticleFormat::V1_17 {
                write_rgb_floats(to, out)?;
            }
        }
        Particle::Item => {
            let stack = ItemStackSerializer::read_template_with_version(read, &CURRENT_MC_VERSION);
            write_nested_item(&stack.ok()?.to_stack(), version, out).ok()?;
        }
        // Needs an origin
        Particle::Vibration if format < ParticleFormat::V1_19 => return None,
        Particle::Vibration if format < ParticleFormat::V1_20_3 => {
            let is_block = read.get_var_int().ok()?.0 == PositionSourceType::Block.to_id();
            out.write_string(if is_block {
                "minecraft:block"
            } else {
                "minecraft:entity"
            })
            .ok()?;
        }
        Particle::Trail if format < ParticleFormat::V1_21_4 => {
            let target = read.read_slice_borrowed(size_of::<[f64; 3]>()).ok()?;
            let color = read.get_i32_be().ok()?;
            let _duration = read.get_var_int().ok()?;
            if format >= ParticleFormat::V1_21_2 {
                out.extend_from_slice(target);
            }
            out.write_i32_be(color).ok()?;
        }
        Particle::OrangePoplarLeaves | Particle::YellowPoplarLeaves
            if (ParticleFormat::V1_21_5..ParticleFormat::V26_3).contains(&format) =>
        {
            let color = if particle == Particle::OrangePoplarLeaves {
                ORANGE_POPLAR_LEAVES_COLOR
            } else {
                YELLOW_POPLAR_LEAVES_COLOR
            };
            out.write_i32_be(color.cast_signed()).ok()?;
        }
        _ if particle.option_fields() == [ParticleField::BlockState] => {
            let state = read.get_var_int().ok()?.0 as u32;
            out.write_var_int(&VarInt(remap_state(state, version) as i32))
                .ok()?;
        }
        _ => {}
    }
    out.extend_from_slice(read);
    Some(())
}

fn read_f32_vec3(read: &mut &[u8]) -> Option<Vector3<f32>> {
    Some(Vector3::new(
        read.get_f32_be().ok()?,
        read.get_f32_be().ok()?,
        read.get_f32_be().ok()?,
    ))
}

fn rgb(color: i32) -> Vector3<f32> {
    let channel = |shift| ((color >> shift) & 0xFF) as f32 / 255.0;
    Vector3::new(channel(16), channel(8), channel(0))
}

/// The color of a particle whose client takes it from the offset, as the speed of a single one.
fn color_as_offset(
    particle: Particle,
    mut options: &[u8],
    version: JavaMinecraftVersion,
) -> Option<Vector3<f32>> {
    const REDSTONE: i32 = 0xFF_0000;

    match particle {
        Particle::EntityEffect if version < JavaMinecraftVersion::V_1_20_5 => {
            Some(rgb(options.get_i32_be().ok()?))
        }
        Particle::Dust | Particle::DustColorTransition
            if version < JavaMinecraftVersion::V_1_13 =>
        {
            // Dust without a speed has this color
            let color = options
                .get_i32_be()
                .ok()
                .filter(|color| *color != REDSTONE)?;
            let mut color = rgb(color);
            // 0 becomes 1
            color.x = color.x.max(f32::MIN_POSITIVE);
            Some(color)
        }
        _ => None,
    }
}

/// `LEVEL_PARTICLES`: 26.3 moved the particle to the front, split the speed per axis, made the
/// count a var int and added a randomization type. Core's writer handles the layouts since 1.13.
pub fn level_particles_from_current(
    mut payload: &[u8],
    version: JavaMinecraftVersion,
) -> Option<Vec<u8>> {
    let mut current_particle = payload;
    let id = payload.get_var_int().ok()?;
    let options = read_particle_options(id, &mut payload).ok()?;
    let force_spawn = payload.get_bool().ok()?;
    let important = payload.get_bool().ok()?;
    let position = Vector3::new(
        payload.get_f64_be().ok()?,
        payload.get_f64_be().ok()?,
        payload.get_f64_be().ok()?,
    );
    let offset = read_f32_vec3(&mut payload)?;
    let speed = read_f32_vec3(&mut payload)?;
    let count = payload.get_var_int().ok()?.0;
    let _randomization = payload.get_var_int().ok()?;

    let particle = Particle::from_id(u16::try_from(id.0).ok()?)?;
    let cloud = if count <= 0 && (speed.x != speed.y || speed.y != speed.z) {
        // A count of 0 uses offset * speed as the velocity, so fold the speeds into the offsets
        let velocity = Vector3::new(offset.x * speed.x, offset.y * speed.y, offset.z * speed.z);
        (velocity, 1.0, count)
    } else {
        // TODO: per axis speeds and the alternative randomization need one packet per
        // particle (ViaBackwards `BlockItemPacketRewriter26_3`); core sends neither yet
        (offset, speed.x, count)
    };
    let (offset, max_speed, count) =
        color_as_offset(particle, options, version).map_or(cloud, |color| (color, 1.0, 0));

    if version < JavaMinecraftVersion::V_1_13 {
        let particle = read_numbered_particle(&mut current_particle, version)?;
        let mut out = Vec::new();
        if version < JavaMinecraftVersion::V_1_8 {
            out.write_string(&particle.name()?).ok()?;
        } else {
            out.write_i32_be(particle.id.into()).ok()?;
            out.write_bool(force_spawn).ok()?;
        }
        for position in [position.x, position.y, position.z] {
            out.write_f32_be(position as f32).ok()?;
        }
        for number in [offset.x, offset.y, offset.z, max_speed] {
            out.write_f32_be(number).ok()?;
        }
        out.write_i32_be(count).ok()?;
        if version >= JavaMinecraftVersion::V_1_8 {
            for argument in particle.arguments() {
                out.write_var_int(&VarInt(*argument)).ok()?;
            }
        }
        return Some(out);
    }

    let mut particle = Vec::new();
    write_particle(&mut current_particle, version, &mut particle)?;
    let mut particle = particle.as_slice();
    let particle_id = particle.get_var_int().ok()?;
    super::legacy_bytes(
        &CParticle::new(
            force_spawn,
            important,
            position,
            offset,
            max_speed,
            count,
            particle_id,
            particle,
        ),
        version,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::legacy::LegacyWrite;
    use pumpkin_data::item::Item;
    use pumpkin_protocol::ClientPacket;

    #[test]
    fn dust_color_becomes_floats_before_1_21_2() {
        let mut current = Vec::new();
        current
            .write_var_int(&VarInt(i32::from(Particle::Dust.to_id())))
            .unwrap();
        current.write_i32_be(0x00FF_0000).unwrap();
        current.write_f32_be(2.0).unwrap();

        let mut out = Vec::new();
        write_particle(
            &mut current.as_slice(),
            JavaMinecraftVersion::V_1_21,
            &mut out,
        )
        .unwrap();
        let id =
            remap_particle_id_for_version(Particle::Dust.to_id(), JavaMinecraftVersion::V_1_21);
        let mut expected = Vec::new();
        expected.write_var_int(&VarInt(i32::from(id))).unwrap();
        for value in [1.0f32, 0.0, 0.0, 2.0] {
            expected.write_f32_be(value).unwrap();
        }
        assert_eq!(out, expected);
    }

    /// Writes `particle` with `options` for `version`, or `None` if it was dropped.
    fn written(
        particle: Particle,
        options: &[u8],
        version: JavaMinecraftVersion,
    ) -> Option<Vec<u8>> {
        let mut current = Vec::new();
        current
            .write_var_int(&VarInt(i32::from(particle.to_id())))
            .unwrap();
        current.extend_from_slice(options);
        let mut read = current.as_slice();
        let mut out = Vec::new();
        write_particle(&mut read, version, &mut out)?;
        assert!(read.is_empty());
        let mut out = out.as_slice();
        assert_eq!(
            out.get_var_int().unwrap().0,
            i32::from(remap_particle_id_for_version(particle.to_id(), version))
        );
        Some(out.to_vec())
    }

    fn floats(values: &[f32]) -> Vec<u8> {
        let mut out = Vec::new();
        for value in values {
            out.write_f32_be(*value).unwrap();
        }
        out
    }

    #[test]
    fn item_particles_have_the_clients_item() {
        use JavaMinecraftVersion as V;

        use crate::remap::item_id_remap::remap_item_id_for_version;

        let apple = Item::APPLE.id;
        // Item, count 1 and no components
        let options = [&var_int(apple)[..], &[1, 0, 0]].concat();
        let client = |version| var_int(remap_item_id_for_version(apple, version));
        for (version, expected) in [
            (
                V::V_1_20_3,
                [&[1][..], &client(V::V_1_20_3), &[1, 0]].concat(),
            ),
            (
                V::V_1_21_4,
                [&[1][..], &client(V::V_1_21_4), &[0, 0]].concat(),
            ),
            (V::V_26_3, [&client(V::V_26_3)[..], &[1, 0, 0]].concat()),
        ] {
            let out = written(Particle::Item, &options, version);
            assert_eq!(out, Some(expected), "{version}");
        }
    }

    fn var_int(value: u16) -> Vec<u8> {
        let mut out = Vec::new();
        out.write_var_int(&VarInt(i32::from(value))).unwrap();
        out
    }

    #[test]
    fn options_fit_the_clients_particle() {
        use JavaMinecraftVersion as V;

        let half = 0.5f32.to_be_bytes();
        let options = |particle, options, version| written(particle, options, version).unwrap();
        // Without options before 26.4
        assert!(options(Particle::BubbleColumnUp, &half, V::V_26_3).is_empty());
        // Clouds before 26.2
        assert!(options(Particle::Geyser, &[0; 4], V::V_26_1).is_empty());
        assert_eq!(options(Particle::Geyser, &[7; 4], V::V_26_2), [7; 4]);
        // Tinted leaves from 1.21.5 on, composter before
        let leaves = |version| options(Particle::OrangePoplarLeaves, &[], version);
        assert!(leaves(V::V_1_21_4).is_empty());
        assert_eq!(leaves(V::V_1_21_5), [0xFF, 0xDB, 0x7A, 0x2A]);
        assert!(leaves(V::V_26_3).is_empty());
    }

    #[test]
    fn vibrations_and_trails_per_version() {
        use JavaMinecraftVersion as V;

        // An entity, its id, the height and the duration
        let vibration = [1, 9, 0, 0, 0, 0, 20];
        let vibration = |version| written(Particle::Vibration, &vibration, version);
        assert_eq!(vibration(V::V_1_18_2), None);
        let named = [&[16][..], b"minecraft:entity", &[9, 0, 0, 0, 0, 20]].concat();
        assert_eq!(vibration(V::V_1_19), Some(named));
        assert_eq!(vibration(V::V_1_20_3), Some(vec![1, 9, 0, 0, 0, 0, 20]));

        let target = [3; 24];
        let trail = [&target[..], &[1, 2, 3, 4], &[20]].concat();
        let trail = |version| written(Particle::Trail, &trail, version).unwrap();
        assert!(trail(V::V_1_20_3).is_empty());
        assert_eq!(trail(V::V_1_21), [1, 2, 3, 4]);
        assert_eq!(trail(V::V_1_21_2), [&target[..], &[1, 2, 3, 4]].concat());
        for version in [V::V_1_20_3, V::V_1_21] {
            assert_eq!(
                remap_particle_id_for_version(Particle::Trail.to_id(), version),
                remap_particle_id_for_version(Particle::EntityEffect.to_id(), version)
            );
        }
    }

    #[test]
    fn dust_color_transition_per_version() {
        let mut options = Vec::new();
        options.write_i32_be(0x00FF_0000).unwrap();
        options.write_i32_be(0x0000_00FF).unwrap();
        options.write_f32_be(2.0).unwrap();
        let transition = |version| written(Particle::DustColorTransition, &options, version);

        assert_eq!(
            transition(JavaMinecraftVersion::V_1_21_2),
            Some(options.clone())
        );
        assert_eq!(
            transition(JavaMinecraftVersion::V_1_20_5),
            Some(floats(&[1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 2.0]))
        );
        assert_eq!(
            transition(JavaMinecraftVersion::V_1_17),
            Some(floats(&[1.0, 0.0, 0.0, 2.0, 0.0, 0.0, 1.0]))
        );
        assert_eq!(
            transition(JavaMinecraftVersion::V_1_16),
            Some(floats(&[1.0, 0.0, 0.0, 2.0]))
        );
        assert_eq!(transition(JavaMinecraftVersion::V_1_12), None);
    }

    #[test]
    fn options_are_dropped_for_option_less_fallbacks() {
        let color = 0x0012_3456i32.to_be_bytes();
        assert_eq!(
            written(
                Particle::TintedLeaves,
                &color,
                JavaMinecraftVersion::V_1_21_4
            ),
            Some(Vec::new())
        );
        assert_eq!(
            written(
                Particle::TintedLeaves,
                &color,
                JavaMinecraftVersion::V_1_21_5
            ),
            Some(color.to_vec())
        );
        assert_eq!(
            written(
                Particle::EntityEffect,
                &color,
                JavaMinecraftVersion::V_1_20_3
            ),
            Some(Vec::new())
        );
        assert_eq!(
            written(Particle::BlockMarker, &[1], JavaMinecraftVersion::V_1_17),
            Some(Vec::new())
        );
        assert_eq!(
            written(Particle::Shriek, &[5], JavaMinecraftVersion::V_1_18),
            Some(Vec::new())
        );
    }

    #[test]
    fn level_particles_use_the_26_2_layout() {
        let flame = VarInt(i32::from(Particle::Flame.to_id()));
        let packet = |id| {
            CParticle::new(
                true,
                false,
                Vector3::new(1.0, 2.0, 3.0),
                Vector3::new(0.1, 0.2, 0.3),
                0.5,
                10,
                id,
                &[],
            )
        };
        let mut current = Vec::new();
        packet(flame)
            .write_packet_data(&mut current, &pumpkin_data::packet::CURRENT_MC_VERSION)
            .unwrap();

        let version = JavaMinecraftVersion::V_26_2;
        let id = remap_particle_id_for_version(Particle::Flame.to_id(), version);
        let mut expected = Vec::new();
        packet(VarInt(i32::from(id)))
            .write_legacy(&mut expected, &version)
            .unwrap();
        assert_eq!(
            level_particles_from_current(&current, version),
            Some(expected)
        );
    }

    /// Without the position, which is always the same.
    fn numbered(particle: Particle, options: &[u8], version: JavaMinecraftVersion) -> Vec<u8> {
        let packet = CParticle::new(
            true,
            false,
            Vector3::new(0.0, 0.0, 0.0),
            Vector3::new(0.5, 0.5, 0.5),
            0.0,
            3,
            VarInt(particle.to_id().into()),
            options,
        );
        let mut current = Vec::new();
        packet
            .write_packet_data(&mut current, &CURRENT_MC_VERSION)
            .unwrap();
        level_particles_from_current(&current, version).unwrap()
    }

    #[test]
    fn particles_are_numbers_before_1_13_and_names_in_1_7() {
        type V = JavaMinecraftVersion;

        let positions = floats(&[0.0; 3]);
        let spread = [floats(&[0.5, 0.5, 0.5, 0.0]), vec![0, 0, 0, 3]].concat();
        let numbered_packet =
            |id: u8, end: &[u8]| [&[0, 0, 0, id, 1], &positions[..], &spread, end].concat();
        let named_packet = |name: &str| {
            let len = [name.len() as u8];
            [&len, name.as_bytes(), &positions, &spread].concat()
        };

        assert_eq!(
            numbered(Particle::Heart, &[], V::V_1_8),
            numbered_packet(34, &[])
        );
        let sweep = |version| numbered(Particle::SweepAttack, &[], version);
        assert_eq!(sweep(V::V_1_12_2), numbered_packet(45, &[]));
        assert_eq!(sweep(V::V_1_8), numbered_packet(9, &[]));
        assert_eq!(sweep(V::V_1_7_6), named_packet("crit"));

        // Red sand is block 12 with metadata 1
        let red_sand = pumpkin_data::Block::RED_SAND.default_state.id.as_u16();
        let red_sand = var_int(red_sand);
        assert_eq!(
            numbered(Particle::Block, &red_sand, V::V_1_12_2),
            numbered_packet(37, &var_int((1 << 12) + 12))
        );
        assert_eq!(
            numbered(Particle::Block, &red_sand, V::V_1_7_6),
            named_packet("blockcrack_12_1")
        );
        // Red wool is item 35 with damage 14
        let red_wool = [&var_int(Item::RED_WOOL.id)[..], &[1, 0, 0]].concat();
        assert_eq!(
            numbered(Particle::Item, &red_wool, V::V_1_8),
            numbered_packet(36, &[35, 14])
        );
    }

    #[test]
    fn colors_are_the_offset_of_one_particle_in_older_clients() {
        type V = JavaMinecraftVersion;

        let one = |color: &[f32; 3]| {
            let color = floats(&[color[0], color[1], color[2], 1.0]);
            [&color[..], &[0; 4]].concat()
        };
        let options = |color: u32| [&color.to_be_bytes()[..], &1.0f32.to_be_bytes()].concat();
        let blue = numbered(Particle::Dust, &options(0x0000_00FF), V::V_1_12_2);
        assert_eq!(blue[17..], one(&[f32::MIN_POSITIVE, 0.0, 1.0]));
        // The usual dust keeps its spread
        let red = numbered(Particle::Dust, &options(0x00FF_0000), V::V_1_12_2);
        assert_eq!(
            red[17..],
            [floats(&[0.5, 0.5, 0.5, 0.0]), vec![0, 0, 0, 3]].concat()
        );

        let effect = 0xFFFF_0000u32.to_be_bytes();
        let effect = numbered(Particle::EntityEffect, &effect, V::V_1_20_3);
        // Id, flag and position
        assert_eq!(effect[1 + 1 + 24..], one(&[1.0, 0.0, 0.0]));
    }
}
