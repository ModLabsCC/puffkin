//! Sounds and particles, which only clients know of.

use puffkin_core::entity::player::Player;
use puffkin_data::{
    BlockStateId,
    game_event::PositionSourceType,
    packet::CURRENT_MC_VERSION,
    particle::{Particle, ParticleField},
    sound::SoundCategory,
};
use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};
use puffkin_protocol::{
    IdOr, SoundEvent,
    codec::{item_stack_seralizer::ItemStackSerializer, var_int::VarInt},
    java::client::play::{CParticle, CSoundEffect},
    ser::{NetworkWriteExt, WritingError},
};
use puffkin_util::math::{position::BlockPos, vector3::Vector3};
use puffkin_world::block::BlockStateCodec;
use soulshale_abi::players::{ParticleSpec, SoundSpec};
use soulshale_plugin_host::api::{Error, Result};

use crate::{convert, items};

/// How far a sound of volume 1 is heard, in blocks.
const SOUND_RANGE: f64 = 16.0;
/// How far particles are sent, and those that are forced.
const PARTICLE_RANGE: f64 = 32.0;
const FORCED_PARTICLE_RANGE: f64 = 512.0;

/// The interface numbers the categories like the game.
const CATEGORIES: [SoundCategory; 11] = [
    SoundCategory::Master,
    SoundCategory::Music,
    SoundCategory::Records,
    SoundCategory::Weather,
    SoundCategory::Blocks,
    SoundCategory::Hostile,
    SoundCategory::Neutral,
    SoundCategory::Players,
    SoundCategory::Ambient,
    SoundCategory::Voice,
    SoundCategory::Ui,
];

pub fn category(source: u32) -> Option<SoundCategory> {
    CATEGORIES.get(source as usize).copied()
}

pub fn sound(spec: &SoundSpec) -> Result<CSoundEffect> {
    let name = convert::qualified(convert::str_of(&spec.sound)?).into_owned();
    let category = category(spec.source).ok_or_else(|| Error::invalid("no such sound source"))?;
    let event = SoundEvent {
        sound_name: name,
        range: None,
    };
    Ok(CSoundEffect::new(
        IdOr::Value(event),
        category,
        &convert::vector(spec.pos),
        spec.volume,
        spec.pitch,
        spec.seed,
    ))
}

pub fn sound_range(spec: &SoundSpec) -> f64 {
    SOUND_RANGE * f64::from(spec.volume.max(1.0))
}

pub const fn particle_range(spec: &ParticleSpec) -> f64 {
    if spec.force == 0 {
        PARTICLE_RANGE
    } else {
        FORCED_PARTICLE_RANGE
    }
}

/// Particles with their encoded options.
pub struct Particles {
    particle: Particle,
    options: Vec<u8>,
    pos: Vector3<f64>,
    spread: Vector3<f32>,
    speed: f32,
    count: i32,
    force: bool,
}

impl Particles {
    pub fn new(spec: &ParticleSpec) -> Result<Self> {
        let (particle, options) = parse(convert::str_of(&spec.particle)?)?;
        Ok(Self {
            particle,
            options,
            pos: convert::vector(spec.pos),
            spread: convert::vector(spec.delta).to_f32_lossy(),
            speed: spec.speed,
            count: spec.count,
            force: spec.force != 0,
        })
    }

    pub fn send(&self, player: &Player) {
        player.try_send_client_packet(&CParticle::new(
            self.force,
            false,
            self.pos,
            self.spread,
            self.speed,
            self.count,
            VarInt(i32::from(self.particle.to_id())),
            &self.options,
        ));
    }
}

/// A particle as `/particle` takes it, such as `minecraft:dust{color:16711680,scale:1.0f}`.
fn parse(text: &str) -> Result<(Particle, Vec<u8>)> {
    let (name, options) = match text.find('{') {
        Some(start) => (&text[..start], convert::snbt_compound(&text[start..])?),
        None => (text, NbtCompound::new()),
    };
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    let particle = Particle::from_name(name).ok_or_else(|| Error::not_found("no such particle"))?;
    let bytes = encode(particle, &options)?;
    Ok((particle, bytes))
}

fn encode(particle: Particle, options: &NbtCompound) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let fields = particle.option_fields().iter().zip(particle.option_names());
    for (index, (field, name)) in fields.enumerate() {
        if let Some(value) = options.get(name) {
            encode_option(&mut bytes, *field, value)?.map_err(|e| Error::invalid(e.to_string()))?;
            continue;
        }
        // Every option with a default is a number of four bytes
        let default = particle
            .default_options()
            .and_then(|all| all.get(index * 4..index * 4 + 4))
            .ok_or_else(|| Error::invalid(format!("the particle needs its {name}")))?;
        bytes.extend_from_slice(default);
    }
    Ok(bytes)
}

fn encode_option(
    bytes: &mut Vec<u8>,
    field: ParticleField,
    value: &NbtTag,
) -> Result<std::result::Result<(), WritingError>> {
    let wrong = || Error::invalid("a particle option of the wrong type");
    Ok(match field {
        ParticleField::BlockState => {
            bytes.write_var_int(&VarInt(i32::from(block_state(value)?.as_u16())))
        }
        ParticleField::Float => bytes.write_f32_be(value.as_numeric_float().ok_or_else(wrong)?),
        ParticleField::Int => bytes.write_i32_be(whole(value).ok_or_else(wrong)?),
        ParticleField::VarInt => bytes.write_var_int(&VarInt(whole(value).ok_or_else(wrong)?)),
        ParticleField::ItemStack => {
            let stack = items::from_tag(value)?;
            ItemStackSerializer::from(stack).write_template_with_version(bytes, &CURRENT_MC_VERSION)
        }
        ParticleField::Vec3 => {
            let Some([x, y, z]) = value.extract_list() else {
                return Err(wrong());
            };
            [x, y, z].into_iter().try_for_each(|axis| {
                bytes.write_f64_be(axis.as_numeric_double().unwrap_or_default())
            })
        }
        ParticleField::PositionSource => {
            let target = value
                .extract_compound()
                .and_then(|source| source.get_int_array("pos"));
            // The other kind, an entity, has no `pos`
            let Some(&[x, y, z]) = target else {
                return Err(Error::unsupported());
            };
            bytes
                .write_var_int(&VarInt(PositionSourceType::Block as i32))
                .and_then(|()| bytes.write_block_pos(&BlockPos::new(x, y, z), &CURRENT_MC_VERSION))
        }
    })
}

fn block_state(value: &NbtTag) -> Result<BlockStateId> {
    let state = match value {
        NbtTag::Compound(state) => BlockStateCodec::state_from_nbt(state),
        NbtTag::String(name) => {
            puffkin_data::Block::from_name(name).map(|block| block.default_state.id)
        }
        _ => None,
    };
    state.ok_or_else(|| Error::invalid("no such block state"))
}

/// A whole number, or a colour as a list of its parts from 0 to 1.
fn whole(value: &NbtTag) -> Option<i32> {
    let Some(parts) = value.extract_list() else {
        return value.as_numeric_int();
    };
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "limited to a byte"
    )]
    let part = |part: &NbtTag| Some((part.as_numeric_float()?.clamp(0.0, 1.0) * 255.0) as u8);
    let alpha = match parts.get(3) {
        Some(alpha) => part(alpha)?,
        None => u8::MAX,
    };
    let color = [
        alpha,
        part(parts.first()?)?,
        part(parts.get(1)?)?,
        part(parts.get(2)?)?,
    ];
    Some(i32::from_be_bytes(color))
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "a test may panic")]
mod tests {
    use super::*;

    #[test]
    fn particle_options_are_encoded_in_the_packet_order() {
        let (particle, bytes) = parse("minecraft:dust{scale:1.0f,color:16711680}").unwrap();
        assert_eq!(particle, Particle::Dust);
        assert_eq!(bytes, [0, 255, 0, 0, 0x3f, 0x80, 0, 0]);
    }

    #[test]
    fn a_missing_option_takes_the_default_or_fails() {
        let (_, bytes) = parse("effect{color:[1.0,0.0,0.0]}").unwrap();
        assert_eq!(bytes, [255, 255, 0, 0, 0x3f, 0x80, 0, 0]);
        assert!(parse("dust").is_err());
        assert!(parse("flame").unwrap().1.is_empty());
    }

    #[test]
    fn a_block_particle_has_its_state_id() {
        let (_, bytes) = parse("block{block_state:{Name:\"minecraft:stone\"}}").unwrap();
        assert_eq!(bytes, [1]);
    }
}
