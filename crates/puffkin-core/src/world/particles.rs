//! Particles at many places, which a plugin shows with one call.

use std::sync::Arc;

use bytes::Bytes;
use puffkin_data::particle::{Particle, ParticleField};
use puffkin_protocol::{
    bedrock::client::level_event::{CLevelEvent, LevelEvent, legacy_particle_type},
    codec::var_int::VarInt,
    java::client::play::CParticle,
};
use puffkin_util::math::vector3::Vector3;
use rand::RngExt;
use tracing::warn;

use super::World;
use crate::{
    entity::player::Player,
    net::{ClientPlatform, java::JavaClient},
};

/// How near a player has to be, as in vanilla `ServerLevel.sendParticles`.
const RANGE: f64 = 32.0;
const FAR_RANGE: f64 = 512.0;
/// Vanilla `ParticleEngine.MAX_PARTICLES_PER_LAYER`. The client drops the oldest ones above it.
const MAX_PLACES: usize = 16_384;
/// Each is a packet of its own for Bedrock clients.
const MAX_BEDROCK_COUNT: i32 = 16;

/// One kind of particle at many places.
pub struct ParticleShape {
    pub particle: Particle,
    /// Its options as Java clients read them. `None` takes the default ones.
    pub options: Option<Vec<u8>>,
    /// How far each one can be from its place.
    pub spread: Vector3<f32>,
    pub speed: f32,
    /// How many there are at each place.
    pub count: i32,
    /// Also shows them to players who are far away or see fewer particles.
    pub far: bool,
    pub places: Vec<Vector3<f64>>,
}

impl ParticleShape {
    fn java_packet(&self, options: &[u8], place: Vector3<f64>) -> Option<Bytes> {
        let packet = CParticle::new(
            self.far,
            false,
            place,
            self.spread,
            self.speed,
            self.count,
            VarInt(i32::from(self.particle.to_id())),
            options,
        );
        JavaClient::encode_packet(&packet).ok()
    }

    /// The color is the first of the options that a particle with a color has.
    const fn bedrock_data(&self, options: &[u8]) -> i32 {
        const OPAQUE: u32 = 0xff00_0000;
        match (self.particle.option_fields().first(), options.first_chunk()) {
            (Some(ParticleField::Int), Some(color)) => {
                (u32::from_be_bytes(*color) | OPAQUE).cast_signed()
            }
            _ => 0,
        }
    }
}

impl World {
    /// Shows it to those of the players who are in this world and near enough to a place.
    pub fn show_particles<'a>(
        &self,
        shape: &ParticleShape,
        players: impl IntoIterator<Item = &'a Arc<Player>>,
    ) {
        let default_options = shape.particle.default_options();
        // The client disconnects when options are missing
        let Some(options) = shape.options.as_deref().or(default_options) else {
            let name = shape.particle.to_name();
            warn!("A plugin shows {name} particles without the options they need");
            return;
        };
        let places = &shape.places[..shape.places.len().min(MAX_PLACES)];
        let range = if shape.far { FAR_RANGE } else { RANGE };
        let mut java_packets = vec![None; places.len()];
        for player in players {
            if !std::ptr::eq(Arc::as_ptr(&player.world()), self) {
                continue;
            }
            let position = player.position();
            let near = (places.iter().zip(&mut java_packets))
                .filter(|(place, _)| place.squared_distance_to_vec(&position) < range * range);
            match player.client.as_ref() {
                ClientPlatform::Java(client) => {
                    for (place, packet) in near {
                        let packet = packet
                            .get_or_insert_with(|| shape.java_packet(options, *place))
                            .clone();
                        let Some(packet) = packet else {
                            let name = shape.particle.to_name();
                            warn!("A plugin shows {name} particles with wrong options");
                            return;
                        };
                        client.try_enqueue_packet(packet);
                    }
                }
                ClientPlatform::Bedrock(client) => {
                    let Some(particle) = legacy_particle_type(shape.particle) else {
                        continue;
                    };
                    let data = shape.bedrock_data(options);
                    for (place, _) in near {
                        for _ in 0..shape.count.clamp(1, MAX_BEDROCK_COUNT) {
                            client.try_enqueue_client_packet(&CLevelEvent {
                                event_id: VarInt(LevelEvent::PARTICLE_MASK | particle),
                                position: spread_out(*place, shape.spread).to_f32_lossy(),
                                data: VarInt(data),
                            });
                        }
                    }
                }
                ClientPlatform::SimulatedPlayer(_) => {}
            }
        }
    }
}

/// What a Java client does by itself for each particle of a packet.
fn spread_out(place: Vector3<f64>, spread: Vector3<f32>) -> Vector3<f64> {
    let offset = |spread: f32| f64::from(spread) * rand::rng().random_range(-1.0..=1.0);
    place + Vector3::new(offset(spread.x), offset(spread.y), offset(spread.z))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        entity::EntityBase,
        net::{GameProfile, PlayerConfig},
        test_support::{
            bedrock_client, bedrock_packets, java_sound_recipient,
            read_java_packets_through_marker, server,
        },
    };
    use puffkin_data::dimension::Dimension;
    use puffkin_protocol::{
        MultiVersionJavaPacket,
        codec::var_uint::VarUInt,
        java::{client::play::CKeepAlive, packet_decoder::TCPNetworkDecoder},
        packet::Packet,
        serial::PacketRead,
    };
    use puffkin_util::{GameMode, version::JavaMinecraftVersion};
    use tokio::io::BufReader;

    const RED: [u8; 4] = [0xff, 0xff, 0, 0];

    fn shape(particle: Particle, options: Option<Vec<u8>>, places: &[f64]) -> ParticleShape {
        ParticleShape {
            particle,
            options,
            spread: Vector3::new(0.0, 0.0, 0.0),
            speed: 0.0,
            count: 1,
            far: false,
            places: (places.iter())
                .map(|x| Vector3::new(*x, 64.0, 0.0))
                .collect(),
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn each_edition_gets_the_places_that_are_near() -> Result<(), Box<dyn std::error::Error>>
    {
        const MARKER: i64 = 7;
        const VERSION: JavaMinecraftVersion = puffkin_data::packet::CURRENT_MC_VERSION;

        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let other_folder = tempfile::tempdir()?;
        let other_world = crate::test_support::world(&other_folder);
        let near = Vector3::new(0.0, 64.0, 0.0);

        let (java, peer) = java_sound_recipient(&server, &world, "java")?;
        java.get_entity().set_pos(near);
        let bedrock_connection = bedrock_client(&server).await?;
        let bedrock = Arc::new(Player::new(
            Arc::new(ClientPlatform::Bedrock(bedrock_connection.clone())),
            GameProfile {
                id: uuid::Uuid::new_v4(),
                name: "bedrock".into(),
                properties: arc_swap::ArcSwap::default(),
                profile_actions: None,
            },
            PlayerConfig::default(),
            &world,
            GameMode::Survival,
        ));
        bedrock.get_entity().set_pos(near);
        let players = [java.clone(), bedrock];
        bedrock_packets(&bedrock_connection).await;

        let red_dust = [&RED[..], &1.0f32.to_be_bytes()].concat();
        let dust = shape(Particle::Dust, Some(red_dust), &[1.0, 31.0, 33.0]);
        world.show_particles(&dust, &players);
        // Bedrock has no composter particles, and dust without its options would disconnect a client
        world.show_particles(&shape(Particle::Composter, None, &[2.0]), &players);
        world.show_particles(&shape(Particle::Dust, None, &[3.0]), &players);
        other_world.show_particles(&dust, &players);

        let client = java.client.java().ok_or("not a Java client")?;
        client.try_enqueue_packet_data(client.serialize_packet(&CKeepAlive::new(MARKER))?);
        let mut decoder = TCPNetworkDecoder::new(BufReader::new(peer));
        let packets = read_java_packets_through_marker(&mut decoder, VERSION, MARKER).await?;
        let particles = packets
            .iter()
            .filter(|packet| packet.id == CParticle::to_id(VERSION));
        let places: Vec<_> = particles
            .flat_map(|packet| {
                let is_at = |x: &f64| {
                    packet
                        .payload
                        .windows(8)
                        .any(|part| part == x.to_be_bytes())
                };
                [1.0, 31.0, 33.0, 2.0, 3.0].into_iter().filter(is_at)
            })
            .collect();
        assert_eq!(places, [1.0, 31.0, 2.0]);

        let mut events = Vec::new();
        for packet in bedrock_packets(&bedrock_connection).await {
            let mut payload = &packet[..];
            if VarUInt::read(&mut payload)?.0.cast_signed() == CLevelEvent::PACKET_ID {
                let event = VarInt::read(&mut payload)?.0;
                let place = Vector3::<f32>::read(&mut payload)?;
                events.push((event, place.x, VarInt::read(&mut payload)?.0));
            }
        }
        let red = i32::from_be_bytes(RED);
        assert_eq!(events, [(0x4021, 1.0, red), (0x4021, 31.0, red)]);
        Ok(())
    }
}
