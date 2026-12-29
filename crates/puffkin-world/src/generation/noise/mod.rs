pub mod aquifer_sampler;
pub mod ore_sampler;
pub mod perlin;
pub mod router;

use puffkin_data::{Block, BlockState, noise_settings::GenerationShapeConfig};
use puffkin_util::{math::vector3::Vector3, random::xoroshiro128::XoroshiroSplitter};

use crate::generation::{
    noise::{
        aquifer_sampler::{
            AquiferSampler, AquiferSamplerImpl, SeaLevelAquiferSampler, WorldAquiferSampler,
        },
        ore_sampler::OreVeinSampler,
    },
    proto_chunk::StandardChunkFluidLevelSampler,
    section_coords,
};

use super::{
    GlobalRandomConfig,
    noise::router::{
        chunk_density_function::ChunkNoiseFunctionBuilderOptions,
        chunk_noise_router::ChunkNoiseRouter,
        density_volume::{DensityBuffer, DensityVolume},
        proto_noise_router::ProtoNoiseRouter,
        surface_height_sampler::SurfaceHeightEstimateSampler,
    },
};

pub const LAVA_BLOCK: Block = Block::LAVA;
pub const WATER_BLOCK: Block = Block::WATER;

pub const CHUNK_DIM: u8 = 16;

pub struct VeinSample {
    pub toggle: f32,
    pub ridged: f32,
}

pub struct ChunkDensities {
    pub density: DensityBuffer,
    veins: Option<[DensityBuffer; 2]>,
}

impl ChunkDensities {
    #[must_use]
    pub const fn has_veins(&self) -> bool {
        self.veins.is_some()
    }

    #[must_use]
    pub fn vein_sample(&self, index: usize) -> Option<VeinSample> {
        self.veins.as_ref().map(|[toggle, ridged]| VeinSample {
            toggle: toggle[index],
            ridged: ridged[index],
        })
    }
}

pub enum BlockStateSampler {
    Aquifer(AquiferSampler),
    Ore(OreVeinSampler),
}

impl BlockStateSampler {
    pub fn sample(
        &mut self,
        router: &mut ChunkNoiseRouter,
        ore_random_deriver: &XoroshiroSplitter,
        pos: &Vector3<i32>,
        density: f32,
        veins: Option<&VeinSample>,
        height_estimator: &mut SurfaceHeightEstimateSampler,
    ) -> (Option<&'static BlockState>, bool) {
        match self {
            Self::Aquifer(aquifer) => aquifer.apply(router, pos, density, height_estimator),
            Self::Ore(ore) => (
                veins.and_then(|veins| ore.sample(router, ore_random_deriver, pos, veins)),
                false,
            ),
        }
    }
}

pub struct ChainedBlockStateSampler {
    pub(crate) samplers: Box<[BlockStateSampler]>,
}

impl ChainedBlockStateSampler {
    #[must_use]
    pub const fn new(samplers: Box<[BlockStateSampler]>) -> Self {
        Self { samplers }
    }

    fn sample(
        &mut self,
        router: &mut ChunkNoiseRouter,
        ore_random_deriver: &XoroshiroSplitter,
        pos: &Vector3<i32>,
        density: f32,
        veins: Option<&VeinSample>,
        height_estimator: &mut SurfaceHeightEstimateSampler,
    ) -> (Option<&'static BlockState>, bool) {
        for sampler in &mut self.samplers {
            let (state, schedule_fluid_update) = sampler.sample(
                router,
                ore_random_deriver,
                pos,
                density,
                veins,
                height_estimator,
            );
            if state.is_some() {
                return (state, schedule_fluid_update);
            }
        }
        (None, false)
    }
}

pub struct ChunkNoiseGenerator<'a> {
    pub state_sampler: ChainedBlockStateSampler,
    generation_shape: &'a GenerationShapeConfig,
    volume: DensityVolume,
    ore_veins: bool,
    pub router: ChunkNoiseRouter<'a>,
}

impl<'a> ChunkNoiseGenerator<'a> {
    #[expect(clippy::too_many_arguments)]
    #[must_use]
    pub fn new(
        noise_router_base: &'a ProtoNoiseRouter,
        random_config: &GlobalRandomConfig,
        volume: DensityVolume,
        generation_shape: &'a GenerationShapeConfig,
        level_sampler: StandardChunkFluidLevelSampler,
        aquifers: bool,
        ore_veins: bool,
        beardifier_structures: Vec<
            crate::generation::noise::router::density_function::beardifier::BeardifierStructure,
        >,
        beardifier_junctions: Vec<
            crate::generation::noise::router::density_function::beardifier::BeardifierJunction,
        >,
        affected_box: Option<puffkin_util::math::block_box::BlockBox>,
    ) -> Self {
        let builder_options = ChunkNoiseFunctionBuilderOptions::new(
            beardifier_structures,
            beardifier_junctions,
            affected_box,
        );

        let aquifer_sampler = if aquifers {
            let section_x = section_coords::block_to_section(volume.min_block_x);
            let section_z = section_coords::block_to_section(volume.min_block_z);
            AquiferSampler::Aquifer(WorldAquiferSampler::new(
                section_x,
                section_z,
                &random_config.aquifer_random_deriver,
                generation_shape.min_y,
                generation_shape.height,
                level_sampler,
            ))
        } else {
            AquiferSampler::SeaLevel(SeaLevelAquiferSampler::new(level_sampler))
        };

        let samplers: Box<[BlockStateSampler]> = if ore_veins {
            Box::new([
                BlockStateSampler::Aquifer(aquifer_sampler),
                BlockStateSampler::Ore(OreVeinSampler),
            ])
        } else {
            Box::new([BlockStateSampler::Aquifer(aquifer_sampler)])
        };
        let state_sampler = ChainedBlockStateSampler::new(samplers);

        let router = if ore_veins {
            ChunkNoiseRouter::generate(noise_router_base, &builder_options)
        } else {
            ChunkNoiseRouter::generate_without_veins(noise_router_base, &builder_options)
        };

        Self {
            state_sampler,
            generation_shape,
            volume,
            ore_veins,
            router,
        }
    }

    #[must_use]
    pub const fn volume(&self) -> &DensityVolume {
        &self.volume
    }

    pub fn sample_density(&mut self) -> ChunkDensities {
        let volume = self.volume;
        self.sample_density_in(&volume)
    }

    /// The volume without the layers at the top that can only be air. `air_above_y` is from
    /// [`Self::air_above_y`].
    pub fn volume_below_open_sky(&mut self, air_above_y: i32) -> DensityVolume {
        let volume = self.volume;
        let layer_height = self.generation_shape.vertical_cell_block_count() as usize;
        let layers = volume.size_y.div_ceil(layer_height);
        // Sampling needs at least one layer.
        let mut keep = air_above_y
            .saturating_sub(volume.min_block_y)
            .saturating_add(1)
            .max(1)
            .unsigned_abs() as usize;
        keep = keep.div_ceil(layer_height).min(layers);
        let mut open_sky = layers;
        // Taller slabs only widen the bounds, so whether one is all air is monotonic.
        while keep < open_sky {
            let bottom = usize::midpoint(keep, open_sky) * layer_height;
            let slab = DensityVolume {
                size_y: volume.size_y - bottom,
                min_block_y: volume.block_y(bottom),
                ..volume
            };
            if self.router.is_never_solid(&slab) {
                open_sky = bottom / layer_height;
            } else {
                keep = bottom / layer_height + 1;
            }
        }
        DensityVolume {
            size_y: (open_sky * layer_height).min(volume.size_y),
            ..volume
        }
    }

    pub fn sample_density_in(&mut self, volume: &DensityVolume) -> ChunkDensities {
        let mut density = DensityBuffer::acquire(volume);
        self.router.final_density_volume(&mut density, volume);
        let veins = self.ore_veins.then(|| {
            let mut toggle = DensityBuffer::acquire(volume);
            self.router.vein_toggle_volume(&mut toggle, volume);
            let mut ridged = DensityBuffer::acquire(volume);
            self.router.vein_ridged_volume(&mut ridged, volume);
            [toggle, ridged]
        });
        ChunkDensities { density, veins }
    }

    pub fn sample_block_state(
        &mut self,
        ore_random_deriver: &XoroshiroSplitter,
        pos: &Vector3<i32>,
        density: f32,
        veins: Option<&VeinSample>,
        height_estimator: &mut SurfaceHeightEstimateSampler,
    ) -> Option<&'static BlockState> {
        self.sample_block_state_with_fluid_update(
            ore_random_deriver,
            pos,
            density,
            veins,
            height_estimator,
        )
        .0
    }

    /// Like `sample_block_state`, plus vanilla's `shouldScheduleFluidUpdate` flag.
    pub fn sample_block_state_with_fluid_update(
        &mut self,
        ore_random_deriver: &XoroshiroSplitter,
        pos: &Vector3<i32>,
        density: f32,
        veins: Option<&VeinSample>,
        height_estimator: &mut SurfaceHeightEstimateSampler,
    ) -> (Option<&'static BlockState>, bool) {
        self.state_sampler.sample(
            &mut self.router,
            ore_random_deriver,
            pos,
            density,
            veins,
            height_estimator,
        )
    }

    /// Blocks above this y are air wherever the density is not positive.
    pub fn air_above_y(&mut self, height_estimator: &mut SurfaceHeightEstimateSampler) -> i32 {
        self.state_sampler
            .samplers
            .iter_mut()
            .map(|sampler| match sampler {
                BlockStateSampler::Aquifer(aquifer) => aquifer.air_above_y(height_estimator),
                // Ore veins only replace solid blocks.
                BlockStateSampler::Ore(_) => i32::MIN,
            })
            .max()
            .unwrap_or(i32::MIN)
    }

    #[inline]
    #[must_use]
    pub const fn min_y(&self) -> i16 {
        self.generation_shape.min_y
    }

    #[inline]
    #[must_use]
    pub const fn height(&self) -> u16 {
        self.generation_shape.height
    }

    #[must_use]
    pub fn into_aquifer(self) -> Option<Box<WorldAquiferSampler>> {
        for sampler in self.state_sampler.samplers {
            if let BlockStateSampler::Aquifer(AquiferSampler::Aquifer(aquifer)) = sampler {
                return Some(Box::new(aquifer));
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::router::surface_height_sampler::SurfaceHeightSamplerBuilderOptions;
    use super::*;
    use crate::generation::generator::{GeneratorInit, VanillaGenerator};
    use crate::generation::noise::aquifer_sampler::FluidLevel;
    use puffkin_data::dimension::Dimension;
    use puffkin_util::world_seed::Seed;

    /// The skipped layers must be air, and skipping them must not move the density below.
    #[test]
    fn open_sky_is_never_solid_and_leaves_the_rest_unchanged() {
        for dimension in [
            Dimension::OVERWORLD,
            Dimension::THE_NETHER,
            Dimension::THE_END,
        ] {
            let mut skipped = 0;
            for (chunk_x, chunk_z) in [(0, 0), (7, 4), (-119, 183), (-595, 544), (1200, -900)] {
                let generator = VanillaGenerator::new(Seed(13579), dimension.clone());
                let settings = generator.settings;
                let shape = &settings.shape;
                let mut noise = ChunkNoiseGenerator::new(
                    &generator.base_router.noise,
                    &generator.random_config,
                    DensityVolume::with_block_step(
                        16,
                        shape.height as usize,
                        16,
                        chunk_x * 16,
                        i32::from(shape.min_y),
                        chunk_z * 16,
                    ),
                    shape,
                    StandardChunkFluidLevelSampler::new(
                        FluidLevel::new(
                            settings.sea_level,
                            Block::from_state_id(settings.default_fluid.id),
                        ),
                        FluidLevel::new(-54, &Block::LAVA),
                    ),
                    settings.aquifers_enabled,
                    false,
                    Vec::new(),
                    Vec::new(),
                    None,
                );
                let mut heights = SurfaceHeightEstimateSampler::generate(
                    &generator.base_router.surface_estimator,
                    &SurfaceHeightSamplerBuilderOptions::new(
                        i32::from(shape.min_y),
                        i32::from(shape.max_y()),
                        shape.vertical_cell_block_count() as usize,
                    ),
                );
                let air_above_y = noise.air_above_y(&mut heights);
                let below = noise.volume_below_open_sky(air_above_y);
                let full = noise.sample_density().density;
                let trimmed = noise.sample_density_in(&below).density;
                skipped += noise.volume.size_y - below.size_y;
                for (full, trimmed) in full
                    .chunks_exact(noise.volume.size_y)
                    .zip(trimmed.chunks_exact(below.size_y))
                {
                    let (kept, sky) = full.split_at(below.size_y);
                    assert!(
                        kept.iter()
                            .zip(trimmed)
                            .all(|(a, b)| a.to_bits() == b.to_bits())
                    );
                    assert!(sky.iter().all(|&density| density <= 0.0));
                }
            }
            // The nether has a roof.
            assert_eq!(skipped > 0, dimension != Dimension::THE_NETHER);
        }
    }
}
