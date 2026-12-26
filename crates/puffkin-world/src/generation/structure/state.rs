use puffkin_data::dimension::Dimension;
use puffkin_data::noise_settings::NoiseSettings;
use puffkin_data::structures::{StructureKeys, StructurePlacementCalculator, StructureSet};
use rustc_hash::FxHashSet;

use super::placement::GlobalStructureCache;
use crate::biome::{BiomeSupplier, FixedBiomeSupplier};
use crate::generation::noise::router::{
    multi_noise_sampler::MultiNoiseSampler, proto_noise_router::ProtoMultiNoiseRouter,
};
use crate::generation::proto_chunk::ProtoChunk;
use puffkin_data::chunk::Biome;

/// Vanilla `ChunkGeneratorStructureState`: the structure sets of a world and where they start.
pub struct StructureState {
    pub calculator: StructurePlacementCalculator,
    pub cache: GlobalStructureCache,
    /// The sets that the generator settings name, even if no biome here has them.
    pub(crate) configured_sets: FxHashSet<usize>,
    pub enabled_sets: FxHashSet<usize>,
    pub possible_biomes: FxHashSet<u16>,
}

impl StructureState {
    /// `overrides` are the names of the only sets that generate.
    #[must_use]
    pub fn new(
        seed: u64,
        possible_biomes: FxHashSet<u16>,
        overrides: Option<&[String]>,
        cache: GlobalStructureCache,
    ) -> Self {
        let configured_sets: FxHashSet<usize> = StructureSet::NAMES
            .iter()
            .enumerate()
            .filter(|&(_, name)| {
                overrides.is_none_or(|overrides| {
                    overrides
                        .iter()
                        .any(|value| value.strip_prefix("minecraft:").unwrap_or(value) == *name)
                })
            })
            .map(|(index, _)| index)
            .collect();
        let enabled_sets = configured_sets
            .iter()
            .copied()
            .filter(|&index| {
                ProtoChunk::get_allowed_biomes(&StructureSet::ALL[index])
                    .iter()
                    .any(|biome| possible_biomes.contains(biome))
            })
            .collect();
        Self {
            calculator: StructurePlacementCalculator::new(seed as i64),
            cache,
            configured_sets,
            enabled_sets,
            possible_biomes,
        }
    }

    /// Whether `/locate` may look for `key` through the set at `set_index`, like vanilla
    /// `ChunkGeneratorStructureState.getPlacementsForStructure`: the set has to generate in
    /// this dimension and one of the structure's own biomes has to be possible here.
    #[must_use]
    pub fn can_locate(&self, set_index: usize, key: StructureKeys) -> bool {
        self.enabled_sets.contains(&set_index)
            && ProtoChunk::structure_biomes(key)
                .iter()
                .any(|biome| self.possible_biomes.contains(biome))
    }
}

/// The heights that structures are placed in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GenerationHeights {
    /// The range of the generator, which vanilla `VerticalAnchor.Context.from` cuts to the world.
    pub min_y: i32,
    pub height: u16,
    pub sea_level: i32,
    /// The range of the world.
    pub world_min_y: i32,
    pub world_height: i32,
}

impl GenerationHeights {
    #[must_use]
    pub fn of_dimension(dimension: &Dimension) -> Self {
        Self::of_noise(NoiseSettings::from_dimension(dimension), dimension)
    }

    #[must_use]
    pub fn of_noise(settings: &NoiseSettings, dimension: &Dimension) -> Self {
        Self::new(
            i32::from(settings.shape.min_y),
            i32::from(settings.shape.height),
            settings.sea_level,
            dimension,
        )
    }

    #[must_use]
    pub fn new(min_y: i32, height: i32, sea_level: i32, dimension: &Dimension) -> Self {
        Self {
            min_y: min_y.max(dimension.min_y),
            height: height.min(dimension.height) as u16,
            sea_level,
            world_min_y: dimension.min_y,
            world_height: dimension.height,
        }
    }
}

/// The biomes that decide where structures start, known before any chunk is generated.
/// The coordinates are in quarters of a block.
pub trait StructureBiomes {
    fn biome(&mut self, x: i32, y: i32, z: i32) -> &'static Biome;
}

/// The biomes of a world with noise. The sampler is only made for the first one.
pub struct SampledBiomes<'a> {
    supplier: &'a dyn BiomeSupplier,
    multi_noise: &'a ProtoMultiNoiseRouter,
    sampler: Option<MultiNoiseSampler<'a>>,
}

impl<'a> SampledBiomes<'a> {
    #[must_use]
    pub const fn new(
        supplier: &'a dyn BiomeSupplier,
        multi_noise: &'a ProtoMultiNoiseRouter,
    ) -> Self {
        Self {
            supplier,
            multi_noise,
            sampler: None,
        }
    }
}

impl StructureBiomes for SampledBiomes<'_> {
    fn biome(&mut self, x: i32, y: i32, z: i32) -> &'static Biome {
        let sampler = self
            .sampler
            .get_or_insert_with(|| MultiNoiseSampler::generate(self.multi_noise));
        self.supplier.biome(x, y, z, sampler)
    }
}

impl StructureBiomes for FixedBiomeSupplier {
    fn biome(&mut self, _x: i32, _y: i32, _z: i32) -> &'static Biome {
        self.biome
    }
}
