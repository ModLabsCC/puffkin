pub mod canyon;
pub mod cave;
pub mod mask;

use crate::ProtoChunk;
use crate::biome::BiomeSupplier;
use crate::generation::generator::VanillaGenerator;
use crate::generation::noise::router::multi_noise_sampler::MultiNoiseSampler;
use crate::generation::{biome_coords, section_coords};
use puffkin_data::block_state::BlockState;
use puffkin_data::carver::{CarverAdditionalConfig, CarverConfig};
use puffkin_data::fluid::Fluid;
use puffkin_util::math::vector2::Vector2;
use puffkin_util::random::{RandomGenerator, RandomImpl};

pub trait CarverOutput {
    fn carve(&mut self, x: usize, y: i32, z: usize);
    fn min_y(&self) -> i32;
    fn max_y(&self) -> i32;
}

#[must_use]
pub fn can_reach(
    chunk_pos: &Vector2<i32>,
    x: f64,
    z: f64,
    current_step: i32,
    total_steps: i32,
    thickness: f32,
) -> bool {
    let x_mid = (chunk_pos.x << 4) as f64 + 8.0;
    let z_mid = (chunk_pos.y << 4) as f64 + 8.0;
    let xd = x - x_mid;
    let zd = z - z_mid;
    let remaining = (total_steps - current_step) as f64;
    let rr = (thickness + 2.0 + 16.0) as f64;
    (xd * xd + zd * zd) - (remaining * remaining) <= rr * rr
}

#[allow(clippy::too_many_arguments)]
pub fn carve_ellipsoid<O, S>(
    chunk_pos: &Vector2<i32>,
    x: f64,
    y: f64,
    z: f64,
    horizontal_radius: f64,
    vertical_radius: f64,
    output: &mut O,
    skip_checker: S,
) where
    O: CarverOutput + ?Sized,
    S: Fn(f64, f64, f64, i32) -> bool,
{
    let center_x = (chunk_pos.x << 4) as f64 + 8.0;
    let center_z = (chunk_pos.y << 4) as f64 + 8.0;
    let max_delta = 16.0 + horizontal_radius * 2.0;

    if (x - center_x).abs() > max_delta || (z - center_z).abs() > max_delta {
        return;
    }

    let chunk_min_x = chunk_pos.x << 4;
    let chunk_min_z = chunk_pos.y << 4;

    let min_x_index = (((x - horizontal_radius).floor() as i32 - chunk_min_x) - 1).max(0) as usize;
    let max_x_index = ((x + horizontal_radius).floor() as i32 - chunk_min_x).clamp(0, 15) as usize;
    let min_y = ((y - vertical_radius).floor() as i32 - 1).max(output.min_y());
    let max_y = ((y + vertical_radius).floor() as i32 + 1).min(output.max_y());
    let min_z_index = (((z - horizontal_radius).floor() as i32 - chunk_min_z) - 1).max(0) as usize;
    let max_z_index = ((z + horizontal_radius).floor() as i32 - chunk_min_z).clamp(0, 15) as usize;

    for x_index in min_x_index..=max_x_index {
        let world_x = chunk_min_x + x_index as i32;
        let xd = (world_x as f64 + 0.5 - x) / horizontal_radius;

        for z_index in min_z_index..=max_z_index {
            let world_z = chunk_min_z + z_index as i32;
            let zd = (world_z as f64 + 0.5 - z) / horizontal_radius;

            if xd * xd + zd * zd < 1.0 {
                for world_y in (min_y + 1..=max_y).rev() {
                    let yd = (world_y as f64 - 0.5 - y) / vertical_radius;
                    if !skip_checker(xd, yd, zd, world_y) {
                        output.carve(x_index, world_y, z_index);
                    }
                }
            }
        }
    }
}

pub trait Carver {
    #[allow(clippy::too_many_arguments)]
    fn carve(
        &self,
        config: &CarverConfig,
        output: &mut dyn CarverOutput,
        random: &mut RandomGenerator,
        chunk_pos: &Vector2<i32>,
        carver_chunk_pos: &Vector2<i32>,
        min_gen_y: i8,
        gen_depth: u16,
        legacy_random_source: bool,
    );
}

/// The blocks of a chunk that carvers remove, if there are any.
pub fn generate_carving_mask(
    chunk: &ProtoChunk,
    generator: &VanillaGenerator,
) -> Option<mask::CarvingMask> {
    if generator.uniform_carvers.is_some_and(<[_]>::is_empty) {
        return None;
    }

    // Vanilla applyCarvers uses a range of 8 chunks (17x17 area)
    let radius = 8;
    let chunk_x = chunk.x;
    let chunk_z = chunk.z;
    let chunk_pos = Vector2::new(chunk_x, chunk_z);

    let supplier: &dyn BiomeSupplier = &generator.biome_supplier;
    let mut multi_noise_sampler = generator
        .uniform_carvers
        .is_none()
        .then(|| MultiNoiseSampler::generate(&generator.base_router.multi_noise));

    let generation_shape = &generator.settings.shape;
    let min_gen_y = generation_shape.min_y;
    let gen_depth = generation_shape.height;
    let protected_blocks_on_top = 7;
    let min_y = min_gen_y as i32 + 1;
    let max_y = (min_gen_y as i32 + gen_depth as i32 - 1) - protected_blocks_on_top;
    let mut mask = mask::CarvingMask::new(min_y, max_y);

    let cave_carver = cave::CaveCarver;
    let canyon_carver = canyon::CanyonCarver;

    for dx in -radius..=radius {
        for dz in -radius..=radius {
            let carver_x = chunk_x + dx;
            let carver_z = chunk_z + dz;
            let carver_chunk_pos = Vector2::new(carver_x, carver_z);

            let carvers = generator.uniform_carvers.unwrap_or_else(|| {
                multi_noise_sampler.as_mut().map_or(&[][..], |sampler| {
                    supplier
                        .biome(
                            biome_coords::from_block(section_coords::section_to_block(carver_x)),
                            0,
                            biome_coords::from_block(section_coords::section_to_block(carver_z)),
                            sampler,
                        )
                        .carvers
                })
            });

            for (index, &config) in carvers.iter().enumerate() {
                let seed = get_large_feature_seed(
                    generator.random_config.seed + index as u64,
                    carver_x,
                    carver_z,
                );
                let mut carver_random =
                    new_carver_random(seed, generator.settings.legacy_random_source);

                if should_carve(config, &mut carver_random) {
                    match config.additional {
                        CarverAdditionalConfig::Cave(_) => {
                            cave_carver.carve(
                                config,
                                &mut mask,
                                &mut carver_random,
                                &chunk_pos,
                                &carver_chunk_pos,
                                min_gen_y,
                                gen_depth,
                                generator.settings.legacy_random_source,
                            );
                        }
                        CarverAdditionalConfig::Canyon(_) => {
                            canyon_carver.carve(
                                config,
                                &mut mask,
                                &mut carver_random,
                                &chunk_pos,
                                &carver_chunk_pos,
                                min_gen_y,
                                gen_depth,
                                generator.settings.legacy_random_source,
                            );
                        }
                    }
                }
            }
        }
    }

    (!mask.is_empty()).then_some(mask)
}

fn should_carve(config: &CarverConfig, random: &mut RandomGenerator) -> bool {
    random.next_f32() <= config.probability
}

fn get_large_feature_seed(seed: u64, chunk_x: i32, chunk_z: i32) -> u64 {
    let mut random = puffkin_util::random::legacy_rand::LegacyRand::from_seed(seed);
    let x_scale = random.next_i64();
    let z_scale = random.next_i64();
    let seed = seed as i64;
    let result =
        (chunk_x as i64).wrapping_mul(x_scale) ^ (chunk_z as i64).wrapping_mul(z_scale) ^ seed;
    result as u64
}

const fn new_carver_random(seed: u64, _non_vanilla_random: bool) -> RandomGenerator {
    RandomGenerator::Legacy(puffkin_util::random::legacy_rand::LegacyRand::from_seed(
        seed,
    ))
}

pub(crate) fn schedule_fluid_tick_for_state(
    chunk: &mut ProtoChunk,
    x: i32,
    y: i32,
    z: i32,
    state: &'static BlockState,
) {
    if state.id == puffkin_data::Block::WATER.default_state.id {
        chunk.schedule_fluid_tick(x, y, z, &Fluid::WATER);
    } else if state.id == puffkin_data::Block::LAVA.default_state.id {
        chunk.schedule_fluid_tick(x, y, z, &Fluid::LAVA);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn biome_carvers_driven_by_data() {
        use puffkin_data::biome::Biome;
        use puffkin_data::carver::{CANYON, CAVE, CAVE_EXTRA_UNDERGROUND, NETHER_CAVE};

        assert_eq!(Biome::PLAINS.carvers.len(), 3);
        assert!(std::ptr::eq(Biome::PLAINS.carvers[0], &CAVE));
        assert!(std::ptr::eq(
            Biome::PLAINS.carvers[1],
            &CAVE_EXTRA_UNDERGROUND
        ));
        assert!(std::ptr::eq(Biome::PLAINS.carvers[2], &CANYON));

        assert_eq!(Biome::NETHER_WASTES.carvers.len(), 1);
        assert!(std::ptr::eq(Biome::NETHER_WASTES.carvers[0], &NETHER_CAVE));

        assert!(Biome::THE_END.carvers.is_empty());
    }
}
