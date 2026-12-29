pub mod canyon;
pub mod cave;
pub mod mask;
pub mod reach;

use self::mask::CarvingMask;
use self::reach::ReachFinder;
use crate::ProtoChunk;
use crate::biome::BiomeSupplier;
use crate::generation::generator::VanillaGenerator;
use crate::generation::noise::router::multi_noise_sampler::MultiNoiseSampler;
use crate::generation::{biome_coords, section_coords};
use puffkin_data::carver::{CarverAdditionalConfig, CarverConfig};
use puffkin_util::math::vector2::Vector2;
use puffkin_util::random::{RandomGenerator, RandomImpl};

/// Vanilla's `applyCarvers` looks for carvers in this many chunks to each side.
const CARVER_RADIUS: i32 = 8;

pub trait CarverOutput {
    /// Whether what is left of a tunnel can still get there.
    fn can_reach(&self, x: f64, z: f64, step: i32, total_steps: i32, thickness: f32) -> bool;

    fn carve_ellipsoid(
        &mut self,
        x: f64,
        y: f64,
        z: f64,
        horizontal_radius: f64,
        vertical_radius: f64,
        skip_checker: impl Fn(f64, f64, f64, i32) -> bool,
    );
}

/// Collects the blocks of one chunk that carvers remove.
pub struct ChunkCarving {
    pub chunk_pos: Vector2<i32>,
    pub mask: CarvingMask,
}

impl CarverOutput for ChunkCarving {
    fn can_reach(&self, x: f64, z: f64, step: i32, total_steps: i32, thickness: f32) -> bool {
        can_reach(&self.chunk_pos, x, z, step, total_steps, thickness)
    }

    fn carve_ellipsoid(
        &mut self,
        x: f64,
        y: f64,
        z: f64,
        horizontal_radius: f64,
        vertical_radius: f64,
        skip_checker: impl Fn(f64, f64, f64, i32) -> bool,
    ) {
        carve_ellipsoid(
            &self.chunk_pos,
            x,
            y,
            z,
            horizontal_radius,
            vertical_radius,
            &mut self.mask,
            skip_checker,
        );
    }
}

#[must_use]
fn can_reach(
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
fn carve_ellipsoid(
    chunk_pos: &Vector2<i32>,
    x: f64,
    y: f64,
    z: f64,
    horizontal_radius: f64,
    vertical_radius: f64,
    mask: &mut CarvingMask,
    skip_checker: impl Fn(f64, f64, f64, i32) -> bool,
) {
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
    let min_y = ((y - vertical_radius).floor() as i32 - 1).max(mask.min_y());
    let max_y = ((y + vertical_radius).floor() as i32 + 1).min(mask.max_y());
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
                        mask.set(x_index, world_y, z_index);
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
        output: &mut impl CarverOutput,
        random: &mut RandomGenerator,
        carver_chunk_pos: &Vector2<i32>,
        min_gen_y: i16,
        gen_depth: u16,
        legacy_random_source: bool,
    );
}

/// Runs the carvers that start in a chunk.
fn carve_from(
    carver_chunk_pos: Vector2<i32>,
    carvers: &[&CarverConfig],
    generator: &VanillaGenerator,
    output: &mut impl CarverOutput,
) {
    let heights = generator.heights();
    let min_gen_y = heights.min_y as i16;
    let gen_depth = heights.height;
    let legacy_random_source = generator.settings.legacy_random_source;
    for (index, &config) in carvers.iter().enumerate() {
        let seed = get_large_feature_seed(
            generator.random_config.seed + index as u64,
            carver_chunk_pos.x,
            carver_chunk_pos.y,
        );
        let mut random = new_carver_random(seed, legacy_random_source);
        if !should_carve(config, &mut random) {
            continue;
        }
        match config.additional {
            CarverAdditionalConfig::Cave(_) => cave::CaveCarver.carve(
                config,
                output,
                &mut random,
                &carver_chunk_pos,
                min_gen_y,
                gen_depth,
                legacy_random_source,
            ),
            CarverAdditionalConfig::Canyon(_) => canyon::CanyonCarver.carve(
                config,
                output,
                &mut random,
                &carver_chunk_pos,
                min_gen_y,
                gen_depth,
                legacy_random_source,
            ),
        }
    }
}

/// The blocks of a chunk that carvers remove, if there are any.
pub fn generate_carving_mask(
    chunk: &ProtoChunk,
    generator: &VanillaGenerator,
) -> Option<mask::CarvingMask> {
    if generator.uniform_carvers.is_some_and(<[_]>::is_empty) {
        return None;
    }

    let chunk_pos = Vector2::new(chunk.x, chunk.z);

    let supplier: &dyn BiomeSupplier = &generator.biome_supplier;
    let mut multi_noise_sampler = generator
        .uniform_carvers
        .is_none()
        .then(|| MultiNoiseSampler::generate(&generator.base_router.multi_noise));

    let heights = generator.heights();
    let protected_blocks_on_top = 7;
    let min_y = heights.min_y + 1;
    let world_top = heights.world_min_y + heights.world_height;
    let max_y =
        (heights.min_y + i32::from(heights.height)).min(world_top) - 1 - protected_blocks_on_top;
    let mut carving = ChunkCarving {
        chunk_pos,
        mask: CarvingMask::new(min_y, max_y),
    };

    let reaches = generator
        .uniform_carvers
        .map(|carvers| (carvers, generator.carver_reach.around(chunk_pos)));
    for dx in -CARVER_RADIUS..=CARVER_RADIUS {
        for dz in -CARVER_RADIUS..=CARVER_RADIUS {
            let carver_chunk_pos = chunk_pos.add_raw(dx, dz);
            if let Some((carvers, reaches)) = &reaches {
                let reach = reaches.get(carver_chunk_pos, || {
                    let mut finder = ReachFinder {
                        carver_chunk_pos,
                        reach: reach::CarverReach::default(),
                    };
                    carve_from(carver_chunk_pos, carvers, generator, &mut finder);
                    finder.reach
                });
                if reach.contains(Vector2::new(-dx, -dz)) {
                    carve_from(carver_chunk_pos, carvers, generator, &mut carving);
                }
                continue;
            }
            let Some(sampler) = &mut multi_noise_sampler else {
                continue;
            };
            let block_x = section_coords::section_to_block(carver_chunk_pos.x);
            let block_z = section_coords::section_to_block(carver_chunk_pos.y);
            let biome = supplier.biome(
                biome_coords::from_block(block_x),
                0,
                biome_coords::from_block(block_z),
                sampler,
            );
            carve_from(carver_chunk_pos, biome.carvers, generator, &mut carving);
        }
    }

    (!carving.mask.is_empty()).then_some(carving.mask)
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
