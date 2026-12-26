use puffkin_data::chunk::Biome;
use puffkin_data::dimension::Dimension;
use puffkin_data::placed_feature::PlacedFeature;
use puffkin_data::{Block, BlockId, BlockState, BlockStateId};
use puffkin_util::{HeightMap, world_seed::Seed};
use rustc_hash::FxHashSet;

use super::StructureContext;
use crate::biome::FixedBiomeSupplier;
use crate::chunk_system::StagedChunkEnum;
use crate::generation::GlobalRandomConfig;
use crate::generation::feature_order::Decoration;
use crate::generation::positions::chunk_pos::{start_block_x, start_block_z};
use crate::generation::proto_chunk::ProtoChunk;
use crate::generation::structure::{
    placement::{GlobalStructureCache, RingBiomes},
    state::{GenerationHeights, StructureState},
    structures::HeightSampler,
};
use crate::world_info::FlatPresetSettings;

/// Vanilla `FlatLevelSource`.
pub struct FlatGenerator {
    pub dimension: Dimension,
    pub random_config: GlobalRandomConfig,
    pub biome: &'static Biome,
    /// From the bottom of the world up. A layer without a state is filled in by a feature.
    layers: Vec<Option<&'static BlockState>>,
    pub structures: StructureState,
    pub decoration: Decoration,
    /// The features that this world adds to those of every biome.
    pub(crate) added_features: &'static [PlacedFeature],
}

impl FlatGenerator {
    /// Vanilla `FlatLevelSource.getMinY`, `getGenDepth` and `getSeaLevel`.
    const MIN_Y: i32 = 0;
    const GEN_DEPTH: i32 = 384;
    const SEA_LEVEL: i32 = -63;
    /// Vanilla `ChunkGeneratorStructureState.createForFlat` ignores the seed of the world here.
    const CONCENTRIC_RINGS_SEED: i64 = 0;

    #[must_use]
    pub fn new(seed: Seed, dimension: Dimension, settings: &FlatPresetSettings) -> Self {
        let biome = Biome::from_name(
            settings
                .biome
                .strip_prefix("minecraft:")
                .unwrap_or(&settings.biome),
        )
        .unwrap_or(&Biome::PLAINS);
        let states: Vec<_> = settings
            .layers
            .iter()
            .flat_map(|layer| {
                let state = Block::from_name(&layer.block)
                    .unwrap_or(&Block::AIR)
                    .default_state;
                std::iter::repeat_n(state, usize::try_from(layer.height).unwrap_or(0))
            })
            .take(dimension.height as usize)
            .collect();
        let is_solid = |state: &BlockState| {
            ProtoChunk::counts_for_heightmap(
                HeightMap::MotionBlocking,
                state,
                BlockId::from_state_id(state.id),
            )
        };
        let structures = StructureState::new(
            seed.0,
            FxHashSet::from_iter([u16::from(biome.id)]),
            settings.structure_overrides_vec().as_deref(),
            GlobalStructureCache::with_background_strongholds(
                Self::CONCENTRIC_RINGS_SEED,
                RingBiomes::Fixed(biome),
            ),
        );
        Self {
            dimension,
            random_config: GlobalRandomConfig::new(seed.0, false),
            biome,
            decoration: Decoration::of_flat_world(
                biome,
                settings,
                // Layers of air count too: they replace the cave air of structures.
                states
                    .iter()
                    .enumerate()
                    .filter(|(_, state)| !is_solid(state))
                    .map(|(height, &state)| (height as i32, state)),
                states.iter().all(|state| state.id == BlockStateId::AIR),
            ),
            layers: states
                .into_iter()
                .map(|state| is_solid(state).then_some(state))
                .collect(),
            structures,
            added_features: if settings.lakes {
                &Decoration::FLAT_WORLD_LAKES
            } else {
                &[]
            },
        }
    }

    #[must_use]
    pub fn heights(&self) -> GenerationHeights {
        GenerationHeights::new(
            Self::MIN_Y,
            Self::GEN_DEPTH,
            Self::SEA_LEVEL,
            &self.dimension,
        )
    }

    #[must_use]
    pub const fn spawn_height(&self) -> i32 {
        self.dimension.min_y + self.layers.len() as i32
    }

    /// Runs `f` with what vanilla structures are placed with in this world.
    pub fn with_structure_context<R>(&self, f: impl FnOnce(StructureContext<'_>) -> R) -> R {
        f(StructureContext {
            state: &self.structures,
            heights: self.heights(),
            starts: self
                .structures
                .cache
                .structure_starts()
                .lookup(&std::cell::Cell::new(false)),
            enabled_sets: &self.structures.enabled_sets,
            height_sampler: &mut LayerHeightSampler(self),
            biomes: &mut FixedBiomeSupplier::new(self.biome),
        })
    }

    pub fn step_to_biomes(&self, chunk: &mut ProtoChunk) {
        chunk.flat_biome_map.fill(self.biome.id);
        chunk.stage = StagedChunkEnum::Biomes;
    }

    pub fn step_to_noise(&self, chunk: &mut ProtoChunk) {
        let start_x = start_block_x(chunk.x);
        let start_z = start_block_z(chunk.z);
        for (y, layer) in (self.dimension.min_y..).zip(&self.layers) {
            let Some(state) = layer else {
                continue;
            };
            for x in 0..16 {
                for z in 0..16 {
                    chunk.set_block_state(start_x + x, y, start_z + z, state);
                }
            }
        }
        chunk.stage = StagedChunkEnum::Noise;
    }

    pub const fn step_to_surface(&self, chunk: &mut ProtoChunk) {
        chunk.stage = StagedChunkEnum::Surface;
    }

    pub const fn step_to_carvers(&self, chunk: &mut ProtoChunk) {
        chunk.snapshot_wg_heightmaps();
        chunk.stage = StagedChunkEnum::Carvers;
    }
}

/// The heights of the layers, before any chunk is generated.
struct LayerHeightSampler<'a>(&'a FlatGenerator);

impl LayerHeightSampler<'_> {
    fn first_free_height(&self, counts: impl Fn(&BlockState) -> bool) -> i32 {
        let top = self
            .0
            .layers
            .iter()
            .rposition(|layer| layer.is_some_and(&counts));
        self.0.dimension.min_y + top.map_or(0, |top| top as i32 + 1)
    }
}

impl HeightSampler for LayerHeightSampler<'_> {
    fn estimate_height(&mut self, _block_x: i32, _block_z: i32) -> i32 {
        self.first_free_height(|_| true)
    }

    fn estimate_ocean_floor_height(&mut self, _block_x: i32, _block_z: i32) -> i32 {
        self.first_free_height(|state| !state.is_liquid_block())
    }

    fn sample_column_block(
        &mut self,
        _block_x: i32,
        _block_z: i32,
        y: i32,
    ) -> Option<&'static BlockState> {
        let layer = usize::try_from(y - self.0.dimension.min_y)
            .ok()
            .and_then(|layer| self.0.layers.get(layer).copied().flatten());
        Some(layer.unwrap_or(Block::AIR.default_state))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layers_without_ground_or_fluid_come_last() {
        let settings = serde_json::from_str(
            r#"{"biome": "minecraft:plains", "layers": [
                {"block": "minecraft:stone", "height": 1},
                {"block": "minecraft:air", "height": 1},
                {"block": "minecraft:short_grass", "height": 1},
                {"block": "minecraft:water", "height": 1}
            ]}"#,
        )
        .unwrap();
        let generator = FlatGenerator::new(Seed(1), Dimension::OVERWORLD, &settings);
        let Decoration::SingleBiome { fill_layers, .. } = &generator.decoration else {
            panic!("a flat world has a single biome");
        };
        let filled: Vec<_> = fill_layers
            .iter()
            .map(|layer| (layer.height, layer.state.id))
            .collect();
        let short_grass = Block::SHORT_GRASS.default_state.id;
        assert_eq!(filled, [(1, BlockStateId::AIR), (2, short_grass)]);
    }
}
