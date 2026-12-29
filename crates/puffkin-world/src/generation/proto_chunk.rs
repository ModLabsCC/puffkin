use std::sync::{Arc, LazyLock, Mutex};

use puffkin_data::block_properties::is_air;
use puffkin_data::chunk::{ChunkStatus, DoublePerlinNoiseParameters};
use puffkin_data::fluid::{Fluid, FluidState};
use puffkin_data::placed_feature::PlacedFeature;
use puffkin_data::structures::{
    Structure, StructureKeys, StructurePlacementType, StructureSet, WeightedEntry,
};
use puffkin_data::tag::RegistryKey;
use puffkin_data::{Block, BlockSet, BlockState, chunk::Biome};
use puffkin_data::{BlockId, BlockStateId, tag};
use puffkin_util::random::xoroshiro128::XoroshiroSplitter;
use puffkin_util::random::{RandomImpl, get_large_feature_seed, legacy_rand::LegacyRand};
use puffkin_util::{
    HeightMap,
    math::{
        block_box::BlockBox, chunk_order::vanilla_order, position::BlockPos, vector2::Vector2,
        vector3::Vector3,
    },
    random::{RandomGenerator, RandomSource, worldgen_random::WorldgenRandom},
    with_avx2,
};
use rustc_hash::{FxHashMap, FxHashSet};

use super::{
    GlobalRandomConfig, biome_coords,
    feature::placed_features::PLACED_FEATURES,
    feature_order::{Decoration, select_features},
    noise::router::{
        multi_noise_sampler::MultiNoiseSampler, proto_noise_router::DoublePerlinNoiseBuilder,
        surface_height_sampler::SurfaceHeightEstimateSampler,
    },
    positions::chunk_pos::{start_block_x, start_block_z},
    section_coords,
    surface::terrain::SurfaceTerrainBuilder,
};
use crate::biome::BiomeSupplier;
use crate::biome::cached_chunk_resolver::CachedChunkBiomeResolver;
use crate::chunk::format::LightContainer;
use crate::chunk::palette::{BlockPalette, SectionBiomePalette};
use crate::chunk::{
    ChunkData, ChunkHeightmapType, ChunkHeightmaps, ChunkLight, ChunkSections, post_processing,
};
use crate::chunk_system::{StagedChunkEnum, generation_cache::SurfaceBiomeNeighborhood};
use crate::generation::generator::{StructureContext, WorldGenerator};
use crate::generation::height_limit::HeightLimitView;
use crate::generation::noise::aquifer_sampler::{FluidLevel, FluidLevelSamplerImpl};
use crate::generation::noise::perlin::DoublePerlinNoiseSampler;
use crate::generation::noise::router::{
    density_volume::DensityVolume, surface_height_sampler::SurfaceHeightSamplerBuilderOptions,
};
use crate::generation::noise::{CHUNK_DIM, ChunkNoiseGenerator};
use crate::generation::section_coords::section_to_block;
use crate::generation::structure::lazily_generate_structure;
use crate::generation::structure::placement::should_generate_structure;
use crate::generation::structure::structures::{
    StructureGeneratorContext, StructureInstance, StructurePiecesCollector,
};
use crate::generation::surface::chunk_terrain_builder::TerrainPass;
use crate::lighting::engine::{BlockLightProvider, SkyLightProvider, proto_light};
use crate::lighting::section_flags::SectionMask;
use crate::{
    chunk::CHUNK_AREA,
    generation::{biome, positions::chunk_pos},
    world::{BlockAccessor, WorldPortalExt},
};
use puffkin_data::loaded_tags::Ids;
use puffkin_data::tag::get_tag_ids;
use puffkin_nbt::compound::NbtCompound;
use puffkin_nbt::tag::NbtTag;

use crate::generation::structure::template::new_block_entity;
use crate::tick::{ScheduledTick, TickPriority};

pub trait GenerationCache: HeightLimitView + BlockAccessor {
    /// A single proto chunk masks world coordinates into its local block array.
    /// Regional caches already route accesses to the owning chunk.
    fn contains_feature_position(&self, _pos: BlockPos) -> bool {
        true
    }

    fn get_center_chunk_mut(&mut self) -> &mut ProtoChunk;
    fn get_center_chunk(&self) -> &ProtoChunk;

    fn get_chunk_mut(&mut self, chunk_x: i32, chunk_z: i32) -> Option<&mut ProtoChunk>;
    fn get_chunk(&self, chunk_x: i32, chunk_z: i32) -> Option<&ProtoChunk>;

    fn try_get_proto_chunk(&self, chunk_x: i32, chunk_z: i32) -> Option<&ProtoChunk>;

    fn get_block_state(&self, pos: &Vector3<i32>) -> BlockStateId;
    fn get_fluid_and_fluid_state(&self, position: &Vector3<i32>) -> (&'static Fluid, FluidState);
    fn get_sky_light_level(&self, pos: &BlockPos) -> u8;
    fn get_block_light_level(&self, pos: &BlockPos) -> u8;
    /// Sets a block like vanilla does with `Block.UPDATE_KNOWN_SHAPE`, which marks nothing for
    /// post-processing.
    fn set_known_shape(&mut self, pos: &Vector3<i32>, block_state: &BlockState);
    /// Vanilla `WorldGenRegion.setBlock`.
    fn set_block_state(&mut self, pos: &Vector3<i32>, block_state: &BlockState) {
        self.set_known_shape(pos, block_state);
        if let Some(marked) = post_process_pos(block_state, BlockPos(*pos)) {
            self.mark_for_post_processing(marked);
        }
    }
    fn add_block_entity(&mut self, pos: &Vector3<i32>, nbt: NbtCompound);
    /// Vanilla `WorldGenRegion.addFreshEntity`, with an entity the way it is saved.
    fn add_entity(&mut self, entity: NbtCompound) {
        if let Some(pos) = entity_position(&entity)
            && let Some(chunk) = self.get_chunk_mut(pos.0.x >> 4, pos.0.z >> 4)
        {
            chunk.entities.push(entity);
        }
    }
    /// Adds an entity of a structure, see [`WorldPortalExt::create_structure_entity`].
    fn add_structure_entity(
        &mut self,
        block_registry: &dyn WorldPortalExt,
        nbt: NbtCompound,
        finalize: bool,
    ) where
        Self: Sized,
    {
        if let Some(entity) = block_registry.create_structure_entity(self, nbt, finalize) {
            self.add_entity(entity);
        }
    }
    fn top_motion_blocking_block_height_exclusive(&self, x: i32, z: i32) -> i32;
    fn top_motion_blocking_block_no_leaves_height_exclusive(&self, x: i32, z: i32) -> i32;
    fn get_top_y(&self, heightmap: &HeightMap, x: i32, z: i32) -> i32;
    fn top_block_height_exclusive(&self, x: i32, z: i32) -> i32;
    fn ocean_floor_height_exclusive(&self, x: i32, z: i32) -> i32;
    fn top_block_wg_height_exclusive(&self, x: i32, z: i32) -> i32 {
        self.get_top_y(&HeightMap::WorldSurfaceWg, x, z)
    }
    fn ocean_floor_wg_height_exclusive(&self, x: i32, z: i32) -> i32 {
        self.get_top_y(&HeightMap::OceanFloorWg, x, z)
    }
    fn is_air(&self, local_pos: &Vector3<i32>) -> bool;
    fn get_biome_for_terrain_gen(&self, x: i32, y: i32, z: i32) -> &'static Biome;
    fn get_blending_data(
        &self,
        chunk_x: i32,
        chunk_z: i32,
    ) -> Option<&crate::generation::blender::blending_data::BlendingData>;
    fn get_sea_level(&self) -> i32 {
        self.get_center_chunk().get_sea_level()
    }

    /// Vanilla `WorldGenLevel.getRandom`, which is not the random source of a feature.
    fn level_random(&self) -> &RandomSource {
        &self.get_center_chunk().level_random
    }

    /// The ticks of a generated chunk don't wait for the `delay`.
    fn schedule_block_tick(
        &mut self,
        pos: BlockPos,
        block: &'static Block,
        _delay: i32,
        priority: TickPriority,
    ) {
        if let Some(chunk) = self.get_chunk_mut(pos.0.x >> 4, pos.0.z >> 4) {
            chunk.schedule_block_tick(pos, block, priority);
        }
    }

    fn schedule_fluid_tick(&mut self, pos: BlockPos, fluid: &'static Fluid, _delay: i32) {
        if let Some(chunk) = self.get_chunk_mut(pos.0.x >> 4, pos.0.z >> 4) {
            chunk.schedule_fluid_tick(pos.0.x, pos.0.y, pos.0.z, fluid);
        }
    }

    /// The position adapts to its surroundings once all the chunks around it are complete.
    fn mark_for_post_processing(&mut self, pos: BlockPos) {
        if let Some(chunk) = self.get_chunk_mut(pos.0.x >> 4, pos.0.z >> 4) {
            chunk.mark_for_post_processing(pos);
        }
    }

    /// Vanilla `Feature.markAboveForPostProcessing`.
    fn mark_above_for_post_processing(&mut self, pos: BlockPos) {
        for height in 1..=2 {
            let above = pos.up_height(height);
            if GenerationCache::get_block_state(self, &above.0)
                .to_state()
                .is_air()
            {
                return;
            }
            self.mark_for_post_processing(above);
        }
    }

    fn is_block_tick_scheduled(&self, pos: BlockPos, block: &Block) -> bool {
        self.get_chunk(pos.0.x >> 4, pos.0.z >> 4)
            .is_some_and(|chunk| {
                let mut ticks = chunk.block_ticks.iter();
                ticks.any(|tick| tick.position == pos && tick.value == block)
            })
    }
}

const AIR_BLOCK: Block = Block::AIR;

/// Vanilla `BlockState.getPostProcessPos`.
fn post_process_pos(state: &BlockState, pos: BlockPos) -> Option<BlockPos> {
    match state.id.to_block_id() {
        BlockId::BROWN_MUSHROOM | BlockId::RED_MUSHROOM => Some(pos),
        BlockId::SOUL_SAND | BlockId::MAGMA_BLOCK => Some(pos.up()),
        _ => None,
    }
}

#[derive(Clone)]
pub struct StandardChunkFluidLevelSampler {
    top_fluid: FluidLevel,
    bottom_fluid: FluidLevel,
    bottom_y: i32,
}

impl StandardChunkFluidLevelSampler {
    #[must_use]
    pub fn new(top_fluid: FluidLevel, bottom_fluid: FluidLevel) -> Self {
        let bottom_y = top_fluid
            .max_y_exclusive()
            .min(bottom_fluid.max_y_exclusive());
        Self {
            top_fluid,
            bottom_fluid,
            bottom_y,
        }
    }

    /// No fluid reaches above this y.
    pub(crate) fn max_fluid_y(&self) -> i32 {
        self.top_fluid
            .max_y_exclusive()
            .max(self.bottom_fluid.max_y_exclusive())
            - 1
    }
}

impl FluidLevelSamplerImpl for StandardChunkFluidLevelSampler {
    fn get_fluid_level(&self, _x: i32, y: i32, _z: i32) -> &FluidLevel {
        if y < self.bottom_y {
            &self.bottom_fluid
        } else {
            &self.top_fluid
        }
    }
}

const DIMENSION_MIN_Y: i32 = -2032;
pub(crate) const WAY_BELOW_MIN_Y: i32 = DIMENSION_MIN_Y << 4;

pub struct ProtoChunk {
    pub x: i32,
    pub z: i32,
    pub default_block: &'static BlockState,
    pub(crate) world_seed: u64,
    biome_mixer_seed: i64,
    pub(crate) flat_block_map: Vec<BlockStateId>,
    /// Sections holding a light emitting block. Set as blocks are written and never cleared, so
    /// it can name a section that no longer emits, but never miss one that does.
    pub(crate) emitter_sections: SectionMask,
    /// The positions vanilla wrote while [`VanillaFeatureCheckpoint`] keeps track of them.
    feature_writes: Option<FxHashSet<(i32, i32, i32)>>,
    pub flat_biome_map: Box<[u8]>,
    /// The biomes of all blocks, known from the surface stage on. Decorating needs those of the
    /// neighbours, too.
    block_biome_ids: Vec<u8>,
    /// Per-block biomes of a finished chunk that is only back here to be relit.
    pub(crate) block_biome_sections: Option<Box<[SectionBiomePalette]>>,
    pub flat_surface_height_map: [i16; CHUNK_AREA],
    pub flat_ocean_floor_height_map: [i16; CHUNK_AREA],
    pub flat_surface_wg_height_map: [i16; CHUNK_AREA],
    pub flat_ocean_floor_wg_height_map: [i16; CHUNK_AREA],
    pub flat_motion_blocking_height_map: [i16; CHUNK_AREA],
    pub flat_motion_blocking_no_leaves_height_map: [i16; CHUNK_AREA],
    pub(crate) structure_starts: FxHashMap<StructureKeys, StructureInstance>,
    pub(crate) structure_references: Vec<(StructureKeys, Arc<Mutex<StructurePiecesCollector>>)>,

    height: u16,
    bottom_y: i16,
    generation_height: u16,
    generation_bottom_y: i16,
    sea_level: i32,
    pub stage: StagedChunkEnum,
    pub light: ChunkLight,
    pub blending_data: Option<crate::generation::blender::blending_data::BlendingData>,
    pub pending_block_entities: Vec<NbtCompound>,
    /// Vanilla `ProtoChunk.entities`. They join the world once the chunk is complete.
    pub entities: Vec<NbtCompound>,
    /// Entities that a plugin's generator asked for. They are created after the animals.
    initial_entities: Vec<NbtCompound>,
    pub block_ticks: Vec<ScheduledTick<&'static Block>>,
    pub fluid_ticks: Vec<ScheduledTick<&'static Fluid>>,
    /// Vanilla `ChunkAccess.postProcessing`, in the order the positions were marked.
    pub post_processing: Vec<BlockPos>,
    pub sky_light_height: u32,
    /// `PuffkinCustomData` carried through generation so a chunk that is loaded, demoted
    /// to a proto chunk and rebuilt does not silently lose it. Plugins own most of what
    /// lives in here; dropping it is data loss, not a recomputable cache miss.
    pub custom_data: NbtCompound,
    /// Root tags Puffkin does not model, carried for the same reason as `custom_data`.
    pub preserved_tags: NbtCompound,
    pub(crate) aquifer_sampler:
        Option<Box<crate::generation::noise::aquifer_sampler::WorldAquiferSampler>>,
    /// Whether the surface stage already did the work of the carvers stage.
    carved: bool,
    /// Vanilla `WorldGenRegion.random` of the current stage.
    pub level_random: Arc<RandomSource>,
    /// The structure whose pieces are being placed. They stay locked meanwhile.
    pub placing_structure: Option<StructureKeys>,
    /// The features that the generator adds to those of every biome.
    pub(crate) added_features: &'static [PlacedFeature],
}

/// The chunk state a Wasm phase can change, including any vanilla work it delegates to.
pub struct WorldgenPhaseSnapshot {
    pub(super) sections: Vec<Option<Box<[BlockStateId]>>>,
    biomes: Box<[u8]>,
    heightmaps: [[i16; CHUNK_AREA]; 6],
    stage: StagedChunkEnum,
    block_entities: Vec<NbtCompound>,
    entity_count: usize,
    initial_entity_count: usize,
    fluid_tick_count: usize,
    post_processing_count: usize,
    vanilla_cache: Option<VanillaPhaseCache>,
}

struct VanillaPhaseCache {
    aquifer_sampler: Option<Box<crate::generation::noise::aquifer_sampler::WorldAquiferSampler>>,
}

/// The effects of completed vanilla decoration on a chunk the guest had already edited.
pub struct VanillaFeatureEdits {
    blocks: Vec<((i32, i32, i32), BlockStateId)>,
    block_entities: Vec<NbtCompound>,
    entities: Vec<NbtCompound>,
    fluid_ticks: Vec<ScheduledTick<&'static Fluid>>,
    post_processing: Vec<BlockPos>,
    stage: StagedChunkEnum,
}

impl WorldgenPhaseSnapshot {
    /// Makes a checkpoint before a guest first writes to a chunk.
    #[must_use]
    pub fn new(chunk: &ProtoChunk) -> Self {
        Self {
            sections: vec![None; chunk.flat_block_map.len() / BlockPalette::VOLUME],
            biomes: chunk.flat_biome_map.clone(),
            heightmaps: [
                chunk.flat_surface_height_map,
                chunk.flat_ocean_floor_height_map,
                chunk.flat_surface_wg_height_map,
                chunk.flat_ocean_floor_wg_height_map,
                chunk.flat_motion_blocking_height_map,
                chunk.flat_motion_blocking_no_leaves_height_map,
            ],
            stage: chunk.stage,
            block_entities: chunk.pending_block_entities.clone(),
            entity_count: chunk.entities.len(),
            initial_entity_count: chunk.initial_entities.len(),
            fluid_tick_count: chunk.fluid_ticks.len(),
            post_processing_count: chunk.post_processing.len(),
            vanilla_cache: None,
        }
    }

    // New sections only need truncating. Copy existing sections once, on their first edit.
    fn save_section(&mut self, chunk: &ProtoChunk, index: usize) {
        if let Some(saved) = self.sections.get_mut(index)
            && saved.is_none()
        {
            let start = index * BlockPalette::VOLUME;
            *saved = Some(chunk.flat_block_map[start..start + BlockPalette::VOLUME].into());
        }
    }

    pub fn set_block_state(
        &mut self,
        chunk: &mut ProtoChunk,
        x: i32,
        y: i32,
        z: i32,
        state: &BlockState,
    ) {
        let local_y = y - i32::from(chunk.bottom_y());
        self.save_section(chunk, (local_y >> 4) as usize);
        chunk.set_block_state(x, y, z, state);
    }

    /// A delegated vanilla phase can edit any section and consumes the generation caches.
    pub fn before_vanilla(&mut self, chunk: &ProtoChunk) {
        for index in 0..self.sections.len() {
            self.save_section(chunk, index);
        }
        self.vanilla_cache = Some(VanillaPhaseCache {
            aquifer_sampler: chunk.aquifer_sampler.clone(),
        });
    }

    /// Records vanilla writes so a trap can discard guest edits without repeating decoration.
    #[must_use]
    pub fn begin_vanilla_features(&self, chunk: &mut ProtoChunk) -> VanillaFeatureCheckpoint {
        chunk.feature_writes = Some(FxHashSet::default());
        VanillaFeatureCheckpoint {
            entities: chunk.entities.len(),
            fluid_ticks: chunk.fluid_ticks.len(),
            post_processing: chunk.post_processing.len(),
        }
    }

    /// Restores the checkpoint and retains any already completed vanilla decoration.
    pub fn restore(self, chunk: &mut ProtoChunk, vanilla: Option<VanillaFeatureEdits>) {
        chunk
            .flat_block_map
            .truncate(self.sections.len() * BlockPalette::VOLUME);
        for (dest, saved) in chunk
            .flat_block_map
            .as_chunks_mut::<{ BlockPalette::VOLUME }>()
            .0
            .iter_mut()
            .zip(self.sections)
        {
            if let Some(blocks) = saved {
                dest.copy_from_slice(&blocks);
            }
        }
        chunk.flat_biome_map = self.biomes;
        [
            chunk.flat_surface_height_map,
            chunk.flat_ocean_floor_height_map,
            chunk.flat_surface_wg_height_map,
            chunk.flat_ocean_floor_wg_height_map,
            chunk.flat_motion_blocking_height_map,
            chunk.flat_motion_blocking_no_leaves_height_map,
        ] = self.heightmaps;
        chunk.stage = self.stage;
        chunk.pending_block_entities = self.block_entities;
        chunk.entities.truncate(self.entity_count);
        chunk.initial_entities.truncate(self.initial_entity_count);
        chunk.fluid_ticks.truncate(self.fluid_tick_count);
        chunk.post_processing.truncate(self.post_processing_count);
        if let Some(cache) = self.vanilla_cache {
            chunk.aquifer_sampler = cache.aquifer_sampler;
        }

        if let Some(vanilla) = vanilla {
            if chunk.flat_surface_wg_height_map[0] == i16::MIN {
                chunk.prime_heightmaps();
                chunk.snapshot_wg_heightmaps();
            }
            for ((x, y, z), state) in vanilla.blocks {
                chunk.set_block_state(x, y, z, state.to_state());
            }
            for block_entity in vanilla.block_entities {
                chunk.add_block_entity(block_entity);
            }
            chunk.entities.extend(vanilla.entities);
            chunk.fluid_ticks.extend(vanilla.fluid_ticks);
            chunk.post_processing.extend(vanilla.post_processing);
            chunk.stage = vanilla.stage;
        }
    }
}

static BLOCKS_MOTION: BlockSet = BlockSet::of(tag::Block::MINECRAFT_BLOCKS_MOTION_IN_HEIGHTMAP);
static BLOCKS_MOTION_NO_LEAVES: BlockSet =
    BlockSet::of(tag::Block::MINECRAFT_BLOCKS_MOTION_IN_HEIGHTMAP_NO_LEAVES);

/// The position in the data of a block entity.
pub(crate) fn block_entity_position(nbt: &NbtCompound) -> Option<BlockPos> {
    Some(BlockPos::new(
        nbt.get_int("x")?,
        nbt.get_int("y")?,
        nbt.get_int("z")?,
    ))
}

/// A spawner after vanilla's `SpawnerBlockEntity.setEntityId`, which leaves the potentials empty.
pub(crate) fn spawner_nbt(position: &Vector3<i32>, mob: &str) -> NbtCompound {
    let mut entity = NbtCompound::new();
    entity.put_string("id", mob.to_owned());
    let mut spawn_data = NbtCompound::new();
    spawn_data.put_compound("entity", entity);
    let mut nbt = NbtCompound::new();
    nbt.put_string("id", "minecraft:mob_spawner".to_owned());
    nbt.put_int("x", position.x);
    nbt.put_int("y", position.y);
    nbt.put_int("z", position.z);
    nbt.put_compound("SpawnData", spawn_data);
    nbt.put_list("SpawnPotentials", Vec::new());
    nbt
}

/// Marks the start of vanilla decoration on a chunk that already has uncommitted guest edits.
pub struct VanillaFeatureCheckpoint {
    entities: usize,
    fluid_ticks: usize,
    post_processing: usize,
}

impl VanillaFeatureCheckpoint {
    /// Retains writes made by vanilla, including writes equal to a preceding guest write.
    #[must_use]
    pub fn finish(self, chunk: &mut ProtoChunk) -> VanillaFeatureEdits {
        let writes = chunk.feature_writes.take().unwrap_or_default();
        let start = (chunk.x << 4, chunk.z << 4);
        VanillaFeatureEdits {
            block_entities: chunk
                .pending_block_entities
                .iter()
                .filter(|nbt| {
                    block_entity_position(nbt).is_some_and(|pos| {
                        writes.contains(&(pos.0.x - start.0, pos.0.y, pos.0.z - start.1))
                    })
                })
                .cloned()
                .collect(),
            blocks: writes
                .into_iter()
                .map(|(x, y, z)| {
                    let state = chunk.get_block_state_raw(x, y - chunk.bottom_y() as i32, z);
                    ((x, y, z), state)
                })
                .collect(),
            entities: chunk.entities[self.entities..].to_vec(),
            fluid_ticks: chunk.fluid_ticks[self.fluid_ticks..].to_vec(),
            post_processing: chunk.post_processing[self.post_processing..].to_vec(),
            stage: chunk.stage,
        }
    }
}

pub struct TerrainCache {
    pub terrain_builder: SurfaceTerrainBuilder,
    pub surface_noise: DoublePerlinNoiseSampler,
    pub secondary_noise: DoublePerlinNoiseSampler,
}

impl TerrainCache {
    #[must_use]
    pub fn from_random(random_config: &GlobalRandomConfig) -> Self {
        let random = &random_config.base_random_deriver;
        let terrain_builder = SurfaceTerrainBuilder::new(random);
        let surface_noise = DoublePerlinNoiseBuilder::get_noise_sampler(
            &random_config.base_random_deriver,
            random_config.legacy_random_source,
            random_config.seed,
            &DoublePerlinNoiseParameters::SURFACE,
        );
        let secondary_noise = DoublePerlinNoiseBuilder::get_noise_sampler(
            &random_config.base_random_deriver,
            random_config.legacy_random_source,
            random_config.seed,
            &DoublePerlinNoiseParameters::SURFACE_SECONDARY,
        );
        Self {
            terrain_builder,
            surface_noise,
            secondary_noise,
        }
    }
}

impl ProtoChunk {
    #[must_use]
    pub const fn get_sea_level(&self) -> i32 {
        self.sea_level
    }

    #[cfg(test)]
    pub(crate) fn has_structure(&self, key: StructureKeys) -> bool {
        self.structure_starts.contains_key(&key)
            || self.structure_references.iter().any(|(k, _)| *k == key)
    }

    #[must_use]
    pub fn new(x: i32, z: i32, generator: &WorldGenerator) -> Self {
        let dimension = generator.dimension();
        let height = dimension.height as u16;
        let bottom_y = dimension.min_y as i16;
        let section_count = (height as usize) / 16;

        let heights = generator.heights();

        let default_block = match generator {
            WorldGenerator::Noise(noise_gen) => noise_gen.default_block,
            WorldGenerator::Flat(_) => Block::AIR.default_state,
            WorldGenerator::Custom(custom_gen) => custom_gen.default_block(),
            WorldGenerator::Hybrid(hybrid) => hybrid.default_block(),
        };
        let biome_mixer_seed = match generator {
            WorldGenerator::Noise(noise_gen) => noise_gen.biome_mixer_seed,
            WorldGenerator::Flat(flat_gen) => crate::biome::hash_seed(flat_gen.random_config.seed),
            WorldGenerator::Custom(custom_gen) => custom_gen.biome_mixer_seed(),
            WorldGenerator::Hybrid(hybrid) => hybrid.biome_mixer_seed(),
        };

        let default_heightmap = [bottom_y - 1; CHUNK_AREA];
        let unprimed_wg_heightmap = [i16::MIN; CHUNK_AREA];
        Self {
            x,
            z,
            default_block,
            world_seed: generator.seed(),
            biome_mixer_seed,
            flat_block_map: Vec::new(),
            emitter_sections: SectionMask::default(),
            feature_writes: None,
            flat_biome_map: vec![
                Biome::PLAINS.id;
                biome_coords::from_block(CHUNK_DIM as i32) as usize
                    * biome_coords::from_block(CHUNK_DIM as i32) as usize
                    * biome_coords::from_block(height as i32) as usize
            ]
            .into_boxed_slice(),
            block_biome_ids: Vec::new(),
            block_biome_sections: None,
            flat_surface_height_map: default_heightmap,
            flat_ocean_floor_height_map: default_heightmap,
            flat_surface_wg_height_map: unprimed_wg_heightmap,
            flat_ocean_floor_wg_height_map: unprimed_wg_heightmap,
            flat_motion_blocking_height_map: default_heightmap,
            flat_motion_blocking_no_leaves_height_map: default_heightmap,
            structure_starts: FxHashMap::default(),
            structure_references: Vec::new(),
            height,
            bottom_y,
            generation_height: heights.height,
            generation_bottom_y: heights.min_y as i16,
            sea_level: heights.sea_level,
            stage: StagedChunkEnum::Empty,
            light: ChunkLight {
                sky_light: (0..section_count)
                    .map(|_| LightContainer::new_empty(0))
                    .collect(),
                block_light: (0..section_count)
                    .map(|_| LightContainer::new_empty(0))
                    .collect(),
            },
            blending_data: None,
            pending_block_entities: Vec::new(),
            entities: Vec::new(),
            initial_entities: Vec::new(),
            block_ticks: Vec::new(),
            fluid_ticks: Vec::new(),
            post_processing: Vec::new(),
            sky_light_height: 0,
            custom_data: NbtCompound::new(),
            preserved_tags: NbtCompound::new(),
            aquifer_sampler: None,
            carved: false,
            level_random: Arc::new(RandomSource::from_seed(0)),
            placing_structure: None,
            added_features: match generator {
                WorldGenerator::Flat(flat_gen) => flat_gen.added_features,
                _ => &[],
            },
        }
    }

    pub(crate) fn store_generation_metadata(&mut self) {
        // Vanilla groups these stages under Terrain. Both disk formats retain extra root tags.
        let stage = match self.stage {
            StagedChunkEnum::Surface if !self.carved => Some("surface"),
            StagedChunkEnum::Surface | StagedChunkEnum::Carvers => Some("carvers"),
            _ => None,
        };
        if let Some(stage) = stage {
            self.preserved_tags
                .put_string("PuffkinTerrainStage", stage.into());
            self.preserved_tags.put_list(
                "PuffkinBlockBiomes",
                self.block_biome_ids
                    .iter()
                    .filter_map(|&id| Biome::from_id(id))
                    .map(|biome| NbtTag::String(biome.registry_id.into()))
                    .collect(),
            );
        }
        let mut entities = std::mem::take(&mut self.entities);
        entities.append(&mut self.initial_entities);
        if !entities.is_empty() {
            self.preserved_tags.put_list(
                "entities",
                entities.into_iter().map(NbtTag::Compound).collect(),
            );
        }
        let min_y = i32::from(self.bottom_y);
        post_processing::store(
            &mut self.preserved_tags,
            &self.post_processing,
            min_y,
            self.height,
        );
    }

    #[must_use]
    pub fn from_chunk_data(
        chunk_data: &ChunkData,
        generator: &super::generator::WorldGenerator,
    ) -> Self {
        let mut proto_chunk = Self::new(chunk_data.x, chunk_data.z, generator);

        proto_chunk.light = chunk_data
            .light_engine
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        proto_chunk
            .blending_data
            .clone_from(&chunk_data.blending_data);
        let mut custom_data = chunk_data
            .custom_data
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // Same lock as the copy, so a quadrant flag cached but not yet persisted isn't lost.
        crate::lighting::SkyLightHeightMigration::persist_locked(chunk_data, &mut custom_data);
        proto_chunk.custom_data = custom_data.clone();
        drop(custom_data);
        proto_chunk.preserved_tags = chunk_data
            .preserved_tags
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        proto_chunk.post_processing =
            post_processing::take(&mut proto_chunk.preserved_tags, chunk_data);

        // Chunks loaded from disk carry their block entities in the chunk data.
        // Keep them so the world can create the block entities when the chunk
        // becomes active, and so saving the chunk again does not drop them.
        proto_chunk.pending_block_entities = chunk_data
            .pending_block_entities
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .values()
            .cloned()
            .collect();

        proto_chunk.copy_sections_from(&chunk_data.section);
        proto_chunk.block_ticks = chunk_data.block_ticks.to_vec();
        proto_chunk.fluid_ticks = chunk_data.fluid_ticks.to_vec();
        // Before its biomes stage a chunk has none to keep. From then on nothing replaces them.
        let has_biomes = !matches!(
            chunk_data.status,
            ChunkStatus::Empty
                | ChunkStatus::StructureStarts
                | ChunkStatus::StructureReferences
                | ChunkStatus::NoiseBiomes
        );
        if has_biomes && chunk_data.section.min_y == i32::from(proto_chunk.bottom_y()) {
            // An official chunk can end with a light-only section above the world, which has
            // no biomes worth keeping.
            let sections = usize::from(proto_chunk.height()) / BlockPalette::SIZE;
            proto_chunk.block_biome_sections = chunk_data
                .section
                .block_biome_sections
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref()
                .and_then(|stored| stored.get(..sections))
                .map(Box::from);
        }

        let mut saved_stage = StagedChunkEnum::from(chunk_data.status);
        if saved_stage == StagedChunkEnum::Noise {
            saved_stage = match proto_chunk.preserved_tags.get_string("PuffkinTerrainStage") {
                Some("surface") => StagedChunkEnum::Surface,
                Some("carvers") => StagedChunkEnum::Carvers,
                _ => saved_stage,
            };
            proto_chunk
                .preserved_tags
                .child_tags
                .remove("PuffkinTerrainStage");
            if let Some(NbtTag::List(biomes)) = proto_chunk
                .preserved_tags
                .child_tags
                .remove("PuffkinBlockBiomes")
            {
                proto_chunk.block_biome_ids = biomes
                    .iter()
                    .filter_map(|name| Biome::from_name(name.extract_string()?))
                    .map(|biome| biome.id)
                    .collect();
            }
        }
        if saved_stage < StagedChunkEnum::Full
            && let Some(NbtTag::List(entities)) =
                proto_chunk.preserved_tags.child_tags.remove("entities")
        {
            // Only an entity that exists has a UUID.
            (proto_chunk.entities, proto_chunk.initial_entities) = entities
                .iter()
                .filter_map(NbtTag::extract_compound)
                .cloned()
                .partition(|entity| entity.get_uuid("UUID").is_some());
        }
        // From the carvers on the heightmaps follow the blocks. Stored ones can be stale
        // (older builds wrote them transposed), and the light pass reads them as column tops.
        if saved_stage >= StagedChunkEnum::Carvers {
            proto_chunk.recompute_heightmaps_from_blocks();
        } else {
            proto_chunk.copy_heightmaps_from(&chunk_data.heightmap, chunk_data.section.min_y);
        }
        proto_chunk.stage = saved_stage;
        if (StagedChunkEnum::StructureStart..StagedChunkEnum::Features).contains(&saved_stage) {
            // Structure starts and references are currently transient proto-chunk data.
            // Rebuild them when resuming a partially generated chunk so structures that
            // cross chunk boundaries are not truncated at the unload boundary.
            proto_chunk.stage = StagedChunkEnum::Biomes;
            generator.with_structure_context(|ctx| proto_chunk.set_structure_starts_in(ctx));
            if saved_stage >= StagedChunkEnum::StructureReferences {
                generator
                    .with_structure_context(|ctx| proto_chunk.set_structure_references_in(ctx));
            }
            proto_chunk.stage = saved_stage;
        }
        proto_chunk
    }

    /// Copies block states and biomes of every section below `height`.
    fn copy_sections_from(&mut self, section_data: &ChunkSections) {
        let block_sections_guard = section_data
            .block_sections
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let biome_sections_guard = section_data
            .biome_sections
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);

        // Dimension bounds are whole sections in vanilla, so sections map one to one.
        let section_count = usize::from(self.height()) / BlockPalette::SIZE;
        let section_offset = (section_data.min_y - i32::from(self.bottom_y())) >> 4;
        let target_section = |section_idx: usize| {
            usize::try_from(section_idx as i32 + section_offset)
                .ok()
                .filter(|&section| section < section_count)
        };
        let is_air_section = |palette: &BlockPalette| matches!(palette, BlockPalette::Homogeneous(id) if *id == BlockStateId::AIR);
        // A new proto chunk is all air, so only other blocks need copying. Size the map once.
        let top_section = block_sections_guard
            .iter()
            .enumerate()
            .take(section_count)
            .filter(|(_, palette)| !is_air_section(palette))
            .filter_map(|(section_idx, _)| target_section(section_idx))
            .max();
        if let Some(top_section) = top_section {
            self.reserve_block_section((top_section * BlockPalette::SIZE) as i32);
        }

        for (section_idx, block_palette) in
            block_sections_guard.iter().enumerate().take(section_count)
        {
            // The heightmaps are restored from the saved ones instead of being updated block
            // by block.
            if !is_air_section(block_palette)
                && let Some(target) = target_section(section_idx)
            {
                // Writes bypass set_block_state, so mark emitters here. Over-marking only costs
                // the light pass a scan.
                if block_palette.max_luminance() > 0 {
                    self.emitter_sections.set(target);
                }
                let (blocks, _) = self
                    .flat_block_map
                    .as_chunks_mut::<{ BlockPalette::VOLUME }>();
                block_palette.write_proto_section(&mut blocks[target]);
            }

            if let Some(biome_palette) = biome_sections_guard.get(section_idx) {
                for x in 0..4 {
                    for y in 0..4 {
                        for z in 0..4 {
                            let biome_id = biome_palette.get(x, y, z);
                            let biome_y_idx = (section_idx * 4) + y;
                            let index = self.local_biome_pos_to_biome_index(
                                x as i32,
                                biome_y_idx as i32,
                                z as i32,
                            );
                            self.flat_biome_map[index] = biome_id;
                        }
                    }
                }
            }
        }
    }

    /// Copies the stored heightmaps into the flat maps.
    fn copy_heightmaps_from(&mut self, heightmaps: &std::sync::Mutex<ChunkHeightmaps>, min_y: i32) {
        let heightmap_data = heightmaps
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);

        let populated_height = (self.flat_block_map.len() / CHUNK_AREA) as i32;
        let bottom_y = i32::from(self.bottom_y());
        for z in 0..16 {
            for x in 0..16 {
                let index = Self::local_position_to_height_map_index(x, z);

                self.flat_motion_blocking_height_map[index] =
                    heightmap_data.get(ChunkHeightmapType::MotionBlocking, x, z, min_y) as i16;
                self.flat_motion_blocking_no_leaves_height_map[index] =
                    heightmap_data.get(ChunkHeightmapType::MotionBlockingNoLeaves, x, z, min_y)
                        as i16;
                let surface_height =
                    heightmap_data.get(ChunkHeightmapType::WorldSurface, x, z, min_y) as i16;
                self.flat_surface_height_map[index] = surface_height;
                self.flat_surface_wg_height_map[index] = surface_height;

                // The ocean floor heightmap is not saved, so take the highest block that
                // blocks movement.
                let ocean_floor = (0..populated_height).rev().find(|&local_y| {
                    let state_id =
                        self.flat_block_map[Self::local_pos_to_block_index(x, local_y, z)];
                    BLOCKS_MOTION.contains(BlockId::from_state_id(state_id))
                });
                if let Some(local_y) = ocean_floor {
                    self.flat_ocean_floor_height_map[index] = (bottom_y + local_y) as i16;
                }
                self.flat_ocean_floor_wg_height_map[index] =
                    self.flat_ocean_floor_height_map[index];
            }
        }
    }

    #[inline]
    #[must_use]
    pub const fn stage_id(&self) -> u8 {
        self.stage as u8
    }

    #[must_use]
    pub const fn height(&self) -> u16 {
        self.height
    }

    #[must_use]
    pub const fn bottom_y(&self) -> i16 {
        self.bottom_y
    }

    #[must_use]
    pub const fn generation_height(&self) -> u16 {
        self.generation_height
    }

    #[must_use]
    pub const fn generation_bottom_y(&self) -> i16 {
        self.generation_bottom_y
    }

    /// Adds a block entity in the place of the one that its block has so far.
    pub fn add_block_entity(&mut self, nbt: NbtCompound) {
        let position = block_entity_position(&nbt);
        match self
            .pending_block_entities
            .iter_mut()
            .find(|other| block_entity_position(other) == position)
        {
            Some(other) => *other = nbt,
            None => self.pending_block_entities.push(nbt),
        }
    }

    /// The part of vanilla's `WorldGenRegion.setBlock` that keeps the block entities up to date.
    fn update_block_entity(&mut self, pos: BlockPos, old: BlockStateId, new: BlockStateId) {
        if old.to_block_id() == new.to_block_id() {
            return;
        }
        let (old, new) = (old.to_block(), new.to_block());
        if !old.has_block_entity() && !new.has_block_entity() {
            return;
        }
        let new = new_block_entity(pos.0, new);
        let is_new = |nbt: &NbtCompound| {
            new.as_ref()
                .is_some_and(|new| new.get_string("id") == nbt.get_string("id"))
        };
        if old.has_block_entity() || new.is_some() {
            // A plugin can set the data before the block.
            self.pending_block_entities
                .retain(|nbt| block_entity_position(nbt) != Some(pos) || is_new(nbt));
        }
        if let Some(new) = new
            && !self
                .pending_block_entities
                .iter()
                .any(|nbt| block_entity_position(nbt) == Some(pos))
        {
            self.pending_block_entities.push(new);
        }
    }

    pub fn take_pending_block_entities(&mut self) -> Vec<NbtCompound> {
        std::mem::take(&mut self.pending_block_entities)
    }

    /// Adds an entity of a plugin's generator from its data. It is created with the animals.
    pub fn add_initial_entity(&mut self, mut nbt: NbtCompound) {
        nbt.child_tags.remove("UUID");
        self.initial_entities.push(nbt);
    }

    pub fn take_initial_entities(&mut self) -> Vec<NbtCompound> {
        std::mem::take(&mut self.initial_entities)
    }

    pub fn schedule_block_tick(
        &mut self,
        position: BlockPos,
        block: &'static Block,
        priority: TickPriority,
    ) {
        self.block_ticks.push(ScheduledTick {
            delay: 0,
            priority,
            position,
            value: block,
        });
    }

    pub fn schedule_fluid_tick(&mut self, x: i32, y: i32, z: i32, fluid: &'static Fluid) {
        self.fluid_ticks.push(ScheduledTick {
            delay: 0,
            priority: TickPriority::Normal,
            position: BlockPos::new(x, y, z),
            value: fluid,
        });
    }

    /// Vanilla `ProtoChunk.markPosForPostProcessing`.
    pub fn mark_for_post_processing(&mut self, pos: BlockPos) {
        if (0..i32::from(self.height())).contains(&(pos.0.y - i32::from(self.bottom_y()))) {
            self.post_processing.push(pos);
        }
    }

    fn update_height_map_column(
        &mut self,
        hm_index: usize,
        local_x: i32,
        local_y: i32,
        local_z: i32,
        y: i16,
        block_state: &BlockState,
    ) {
        if y < self.flat_ocean_floor_height_map[hm_index]
            .min(self.flat_motion_blocking_no_leaves_height_map[hm_index])
        {
            return;
        }
        let is_not_air = !block_state.is_air();
        let block = BlockId::from_state_id(block_state.id);
        let is_liquid = block_state.is_liquid();
        let is_ocean_floor = BLOCKS_MOTION.contains(block);
        let motion_blocking = is_ocean_floor || is_liquid;
        let motion_blocking_no_leaves = BLOCKS_MOTION_NO_LEAVES.contains(block) || is_liquid;

        if is_not_air && y > self.flat_surface_height_map[hm_index] {
            self.flat_surface_height_map[hm_index] = y;
        }
        if is_ocean_floor && y > self.flat_ocean_floor_height_map[hm_index] {
            self.flat_ocean_floor_height_map[hm_index] = y;
        }
        if motion_blocking && y > self.flat_motion_blocking_height_map[hm_index] {
            self.flat_motion_blocking_height_map[hm_index] = y;
        }
        if motion_blocking_no_leaves && y > self.flat_motion_blocking_no_leaves_height_map[hm_index]
        {
            self.flat_motion_blocking_no_leaves_height_map[hm_index] = y;
        }

        let mut lower_surface = !is_not_air && y == self.flat_surface_height_map[hm_index];
        let mut lower_ocean = !is_ocean_floor && y == self.flat_ocean_floor_height_map[hm_index];
        let mut lower_mb = !motion_blocking && y == self.flat_motion_blocking_height_map[hm_index];
        let mut lower_mb_no_leaves = !motion_blocking_no_leaves
            && y == self.flat_motion_blocking_no_leaves_height_map[hm_index];

        if lower_surface || lower_ocean || lower_mb || lower_mb_no_leaves {
            let bottom_y = self.bottom_y() as i32;
            let default_y = (bottom_y - 1) as i16;
            if lower_surface {
                self.flat_surface_height_map[hm_index] = default_y;
            }
            if lower_ocean {
                self.flat_ocean_floor_height_map[hm_index] = default_y;
            }
            if lower_mb {
                self.flat_motion_blocking_height_map[hm_index] = default_y;
            }
            if lower_mb_no_leaves {
                self.flat_motion_blocking_no_leaves_height_map[hm_index] = default_y;
            }

            for scan_local_y in (0..local_y).rev() {
                let idx = Self::local_pos_to_block_index(local_x, scan_local_y, local_z);
                let Some(&state_id) = self.flat_block_map.get(idx) else {
                    continue;
                };
                if state_id == BlockStateId::AIR {
                    continue;
                }
                let state = state_id.to_state();
                if state.is_air() {
                    continue;
                }
                let scan_y = (bottom_y + scan_local_y) as i16;
                if lower_surface {
                    self.flat_surface_height_map[hm_index] = scan_y;
                    lower_surface = false;
                }
                let block = BlockId::from_state_id(state_id);
                let blocks_motion = BLOCKS_MOTION.contains(block);
                if lower_ocean && blocks_motion {
                    self.flat_ocean_floor_height_map[hm_index] = scan_y;
                    lower_ocean = false;
                }
                let is_liquid = state.is_liquid();
                if lower_mb && (blocks_motion || is_liquid) {
                    self.flat_motion_blocking_height_map[hm_index] = scan_y;
                    lower_mb = false;
                }
                if lower_mb_no_leaves && (BLOCKS_MOTION_NO_LEAVES.contains(block) || is_liquid) {
                    self.flat_motion_blocking_no_leaves_height_map[hm_index] = scan_y;
                    lower_mb_no_leaves = false;
                }
                if !(lower_surface || lower_ocean || lower_mb || lower_mb_no_leaves) {
                    break;
                }
            }
        }
    }

    #[must_use]
    pub const fn get_top_y(&self, heightmap: &HeightMap, x: i32, z: i32) -> i32 {
        match heightmap {
            HeightMap::WorldSurfaceWg => self.top_block_wg_height_exclusive(x, z),
            HeightMap::WorldSurface => self.top_block_height_exclusive(x, z),
            HeightMap::OceanFloorWg => self.ocean_floor_wg_height_exclusive(x, z),
            HeightMap::OceanFloor => self.ocean_floor_height_exclusive(x, z),
            HeightMap::MotionBlocking => self.top_motion_blocking_block_height_exclusive(x, z),
            HeightMap::MotionBlockingNoLeaves => {
                self.top_motion_blocking_block_no_leaves_height_exclusive(x, z)
            }
        }
    }

    pub fn prime_heightmaps(&mut self) {
        let bottom_y = self.bottom_y() as i32;
        let max_populated_y = bottom_y + (self.flat_block_map.len() / CHUNK_AREA) as i32 - 1;
        let top_y = (bottom_y + self.height() as i32 - 1).min(max_populated_y);

        for lx in 0..16 {
            for lz in 0..16 {
                let index = Self::local_position_to_height_map_index(lx, lz);
                let prev_surface = self.flat_surface_height_map[index];
                let col_top_y = if prev_surface == i16::MIN {
                    top_y
                } else {
                    (prev_surface as i32).min(top_y)
                };
                self.scan_heightmap_column(index, lx, lz, bottom_y, col_top_y);
            }
        }
    }

    /// Rebuilds every heightmap from the blocks, over the whole stored column. A chunk
    /// loaded from disk can carry stale heightmaps, and can hold blocks above the
    /// previous surface estimate used by `prime_heightmaps`.
    pub fn recompute_heightmaps_from_blocks(&mut self) {
        let bottom_y = self.bottom_y() as i32;
        let top_y = bottom_y + (self.flat_block_map.len() / CHUNK_AREA) as i32 - 1;
        for lx in 0..16 {
            for lz in 0..16 {
                let index = Self::local_position_to_height_map_index(lx, lz);
                self.scan_heightmap_column(index, lx, lz, bottom_y, top_y);
            }
        }
        self.snapshot_wg_heightmaps();
    }

    /// Sets the four heightmaps of one column from its highest matching block at or below
    /// `top_y`, or to below the world when there is none.
    fn scan_heightmap_column(&mut self, index: usize, lx: i32, lz: i32, bottom_y: i32, top_y: i32) {
        let default_y = (self.bottom_y() as i32 - 1) as i16;
        let mut surface_found = false;
        let mut ocean_floor_found = false;
        let mut motion_blocking_found = false;
        let mut motion_blocking_no_leaves_found = false;

        self.flat_surface_height_map[index] = default_y;
        self.flat_ocean_floor_height_map[index] = default_y;
        self.flat_motion_blocking_height_map[index] = default_y;
        self.flat_motion_blocking_no_leaves_height_map[index] = default_y;

        for y in (bottom_y..=top_y).rev() {
            let block_index = Self::local_pos_to_block_index(lx, y - bottom_y, lz);
            let Some(&state_id) = self.flat_block_map.get(block_index) else {
                continue;
            };
            if state_id == BlockStateId::AIR {
                continue;
            }
            let state = state_id.to_state();
            if !state.is_air() {
                if !surface_found {
                    self.flat_surface_height_map[index] = y as i16;
                    surface_found = true;
                }
                let block = BlockId::from_state_id(state_id);
                let blocks_motion = BLOCKS_MOTION.contains(block);
                if blocks_motion && !ocean_floor_found {
                    self.flat_ocean_floor_height_map[index] = y as i16;
                    ocean_floor_found = true;
                }
                let is_liquid = state.is_liquid();
                if (blocks_motion || is_liquid) && !motion_blocking_found {
                    self.flat_motion_blocking_height_map[index] = y as i16;
                    motion_blocking_found = true;
                }
                if !motion_blocking_no_leaves_found
                    && (BLOCKS_MOTION_NO_LEAVES.contains(block) || is_liquid)
                {
                    self.flat_motion_blocking_no_leaves_height_map[index] = y as i16;
                    motion_blocking_no_leaves_found = true;
                }
            }
            if surface_found
                && ocean_floor_found
                && motion_blocking_found
                && motion_blocking_no_leaves_found
            {
                break;
            }
        }
    }

    /// Whether `state` of `block` raises heightmap `kind` to its height.
    #[must_use]
    pub fn counts_for_heightmap(kind: HeightMap, state: &BlockState, block: BlockId) -> bool {
        match kind {
            HeightMap::WorldSurfaceWg | HeightMap::WorldSurface => !state.is_air(),
            HeightMap::OceanFloorWg | HeightMap::OceanFloor => BLOCKS_MOTION.contains(block),
            HeightMap::MotionBlocking => BLOCKS_MOTION.contains(block) || state.is_liquid(),
            HeightMap::MotionBlockingNoLeaves => {
                BLOCKS_MOTION_NO_LEAVES.contains(block) || state.is_liquid()
            }
        }
    }

    #[inline]
    pub const fn snapshot_wg_heightmaps(&mut self) {
        self.flat_surface_wg_height_map = self.flat_surface_height_map;
        self.flat_ocean_floor_wg_height_map = self.flat_ocean_floor_height_map;
    }

    #[must_use]
    pub const fn top_block_height_exclusive(&self, x: i32, z: i32) -> i32 {
        let index = Self::local_position_to_height_map_index(x & 15, z & 15);
        self.flat_surface_height_map[index] as i32 + 1
    }

    #[must_use]
    pub const fn top_block_wg_height_exclusive(&self, x: i32, z: i32) -> i32 {
        let index = Self::local_position_to_height_map_index(x & 15, z & 15);
        self.flat_surface_wg_height_map[index] as i32 + 1
    }

    #[must_use]
    pub const fn ocean_floor_height_exclusive(&self, x: i32, z: i32) -> i32 {
        let index = Self::local_position_to_height_map_index(x & 15, z & 15);
        self.flat_ocean_floor_height_map[index] as i32 + 1
    }

    #[must_use]
    pub const fn ocean_floor_wg_height_exclusive(&self, x: i32, z: i32) -> i32 {
        let index = Self::local_position_to_height_map_index(x & 15, z & 15);
        self.flat_ocean_floor_wg_height_map[index] as i32 + 1
    }

    #[must_use]
    pub const fn top_motion_blocking_block_height_exclusive(&self, x: i32, z: i32) -> i32 {
        let index = Self::local_position_to_height_map_index(x & 15, z & 15);
        self.flat_motion_blocking_height_map[index] as i32 + 1
    }

    #[must_use]
    pub const fn top_motion_blocking_block_no_leaves_height_exclusive(
        &self,
        x: i32,
        z: i32,
    ) -> i32 {
        let index = Self::local_position_to_height_map_index(x & 15, z & 15);
        self.flat_motion_blocking_no_leaves_height_map[index] as i32 + 1
    }

    #[inline]
    pub(crate) const fn local_position_to_height_map_index(x: i32, z: i32) -> usize {
        x as usize * CHUNK_DIM as usize + z as usize
    }

    #[inline]
    const fn local_pos_to_block_index(x: i32, y: i32, z: i32) -> usize {
        ((y as usize) >> 4) * BlockPalette::VOLUME
            + (x as usize) * CHUNK_AREA
            + ((y as usize) & 15) * CHUNK_DIM as usize
            + z as usize
    }

    #[inline]
    #[must_use]
    pub const fn local_biome_pos_to_biome_index(&self, x: i32, y: i32, z: i32) -> usize {
        let biome_height = self.height() as usize >> 2;
        biome_height * biome_coords::from_block(CHUNK_DIM as i32) as usize * x as usize
            + biome_coords::from_block(CHUNK_DIM as i32) as usize * y as usize
            + z as usize
    }

    #[inline]
    #[must_use]
    pub fn is_air(&self, local_pos: &Vector3<i32>) -> bool {
        is_air(self.get_block_state(local_pos))
    }

    #[inline]
    #[must_use]
    pub fn get_block_state_raw(&self, x: i32, y: i32, z: i32) -> BlockStateId {
        debug_assert!((0..i32::from(self.height())).contains(&y));
        Self::block_in(&self.flat_block_map, x, y, z)
    }

    /// Reads a detached `flat_block_map`, so callers can hold other fields mutably meanwhile.
    #[inline]
    #[must_use]
    pub(crate) fn block_in(map: &[BlockStateId], x: i32, y: i32, z: i32) -> BlockStateId {
        map.get(Self::local_pos_to_block_index(x, y, z))
            .copied()
            .unwrap_or(BlockStateId::AIR)
    }

    #[inline]
    #[must_use]
    pub fn get_block_state(&self, local_pos: &Vector3<i32>) -> BlockStateId {
        let local_y = local_pos.y - self.bottom_y() as i32;
        if local_y < 0 || local_y >= self.height() as i32 {
            return Block::VOID_AIR.default_state.id;
        }
        self.get_block_state_raw(local_pos.x & 15, local_y, local_pos.z & 15)
    }

    /// The blocks of a column below a solid one, from the top down with their y.
    pub(crate) fn blocks_below_solid(
        &self,
        solid: &Vector3<i32>,
    ) -> impl Iterator<Item = (i32, BlockStateId)> {
        let (x, z) = (solid.x & 15, solid.z & 15);
        let min_y = i32::from(self.bottom_y());
        let top = solid.y - min_y - 1;
        (0..=top >> 4).rev().flat_map(move |section| {
            let bottom = section << 4;
            let first = Self::local_pos_to_block_index(x, bottom, z);
            let last = Self::local_pos_to_block_index(x, top.min(bottom + 15), z);
            // There are no sections missing below a solid block.
            self.flat_block_map[first..=last]
                .iter()
                .step_by(CHUNK_DIM as usize)
                .enumerate()
                .rev()
                .map(move |(i, &id)| (min_y + bottom + i as i32, id))
        })
    }

    /// Grows `flat_block_map` with air up to the end of the section holding `local_y`. This
    /// happens once per section, so keep it out of the per-block paths.
    #[cold]
    #[inline(never)]
    fn reserve_block_section(&mut self, local_y: i32) {
        let section_end = ((local_y as usize >> 4) + 1) * BlockPalette::VOLUME;
        if section_end > self.flat_block_map.len() {
            self.flat_block_map
                .reserve_exact(section_end - self.flat_block_map.len());
            self.flat_block_map.resize(section_end, BlockStateId::AIR);
        }
    }

    pub fn set_block_state(&mut self, x: i32, y: i32, z: i32, block_state: &BlockState) {
        let local_x = x & 15;
        let local_y = y - self.bottom_y() as i32;
        let local_z = z & 15;

        if local_y < 0 || local_y >= self.height() as i32 {
            return;
        }

        if block_state.luminance > 0 {
            self.emitter_sections.set((local_y >> 4) as usize);
        }

        let index = Self::local_pos_to_block_index(local_x, local_y, local_z);
        if let Some(writes) = self.feature_writes.as_mut() {
            writes.insert((local_x, y, local_z));
        }
        if index >= self.flat_block_map.len() {
            if block_state.id == BlockStateId::AIR {
                return;
            }
            self.reserve_block_section(local_y);
        } else if self.flat_block_map[index] == block_state.id {
            return;
        }
        let old = std::mem::replace(&mut self.flat_block_map[index], block_state.id);
        let pos = BlockPos::new((self.x << 4) + local_x, y, (self.z << 4) + local_z);
        self.update_block_entity(pos, old, block_state.id);

        let hm_index = Self::local_position_to_height_map_index(local_x, local_z);
        self.update_height_map_column(hm_index, local_x, local_y, local_z, y as i16, block_state);
    }

    /// Sets the blocks of a column from `top_y` down to `bottom_y`, which must be inside of the
    /// world. The result is that of [`Self::set_block_state`] if the blocks were air, or if they
    /// were solid and [`Self::keeps_height_maps`] holds for the new one.
    pub(crate) fn fill_column(
        &mut self,
        x: i32,
        z: i32,
        bottom_y: i32,
        top_y: i32,
        block_state: &BlockState,
    ) {
        debug_assert!(bottom_y <= top_y);
        let (local_x, local_z) = (x & 15, z & 15);
        let min_y = i32::from(self.bottom_y());
        let (bottom, top) = (bottom_y - min_y, top_y - min_y);
        if Self::local_pos_to_block_index(local_x, top, local_z) >= self.flat_block_map.len() {
            self.reserve_block_section(top);
        }
        let mut section_top = top;
        while section_top >= bottom {
            let section_bottom = (section_top & !15).max(bottom);
            if block_state.luminance > 0 {
                self.emitter_sections.set((section_top >> 4) as usize);
            }
            let first = Self::local_pos_to_block_index(local_x, section_bottom, local_z);
            let last = Self::local_pos_to_block_index(local_x, section_top, local_z);
            for id in self.flat_block_map[first..=last]
                .iter_mut()
                .step_by(CHUNK_DIM as usize)
            {
                *id = block_state.id;
            }
            section_top = section_bottom - 1;
        }
        // Everything below the highest block of a run is covered by it in every height map.
        let hm_index = Self::local_position_to_height_map_index(local_x, local_z);
        self.update_height_map_column(hm_index, local_x, top, local_z, top_y as i16, block_state);
    }

    /// Whether [`Self::fill_column`] can put this block in place of solid ones.
    pub(crate) fn keeps_height_maps(&self, block_state: &BlockState) -> bool {
        let block = BlockId::from_state_id(block_state.id);
        BLOCKS_MOTION.contains(block)
            && BLOCKS_MOTION_NO_LEAVES.contains(block)
            // Only the blocks of plugins' generators have any here.
            && self.pending_block_entities.is_empty()
            && self.feature_writes.is_none()
    }

    #[inline]
    #[must_use]
    pub fn get_biome(&self, x: i32, y: i32, z: i32) -> &'static Biome {
        Biome::from_id(self.get_biome_id(x, y, z)).unwrap_or(&Biome::PLAINS)
    }

    #[inline]
    #[must_use]
    pub fn get_biome_id(&self, x: i32, y: i32, z: i32) -> u8 {
        let index = self.local_biome_pos_to_biome_index(
            x & 3,
            y - biome_coords::from_block(self.bottom_y() as i32),
            z & 3,
        );
        self.flat_biome_map[index]
    }

    pub fn step_to_biomes(&mut self, generator: &super::generator::VanillaGenerator) {
        debug_assert_eq!(self.stage, StagedChunkEnum::Empty);
        let mut multi_noise_sampler =
            MultiNoiseSampler::generate(&generator.base_router.multi_noise);
        self.populate_biomes(generator, &mut multi_noise_sampler);
        self.stage = StagedChunkEnum::Biomes;
    }

    #[expect(clippy::too_many_lines)]
    pub fn step_to_noise(&mut self, generator: &super::generator::VanillaGenerator) {
        debug_assert_eq!(self.stage, StagedChunkEnum::StructureReferences);
        let settings = generator.settings;
        let generation_shape = &settings.shape;
        if generation_shape.height == 0 {
            // The dimension is entirely above or below the terrain.
            self.stage = StagedChunkEnum::Noise;
            return;
        }
        let start_x = start_block_x(self.x);
        let start_z = start_block_z(self.z);

        let sampler = StandardChunkFluidLevelSampler::new(
            FluidLevel::new(
                settings.sea_level,
                Block::from_state_id(settings.default_fluid.id),
            ),
            FluidLevel::new(-54, &Block::LAVA),
        );

        let mut beardifier_structures = Vec::new();
        let mut beardifier_junctions = Vec::new();
        let mut any_piece_bounding_box: Option<BlockBox> = None;

        let chunk_start_x = self.start_block_x();
        let chunk_start_z = self.start_block_z();
        let mut seen_collectors: Vec<&Arc<Mutex<StructurePiecesCollector>>> = Vec::new();

        for (key, collector) in self
            .structure_starts
            .iter()
            .map(|(k, inst)| {
                let col = match inst {
                    StructureInstance::Start(pos) => &pos.collector,
                    StructureInstance::Reference(collector) => collector,
                };
                (k, col)
            })
            .chain(self.structure_references.iter().map(|(k, col)| (k, col)))
        {
            if seen_collectors
                .iter()
                .any(|seen| Arc::ptr_eq(seen, collector))
            {
                continue;
            }
            seen_collectors.push(collector);
            let structure = puffkin_data::structures::Structure::get(key);
            let terrain_adaptation = structure.terrain_adaptation;

            // Vanilla strictly skips filtering Beardifier parts if adaptation is None early-on
            if terrain_adaptation == puffkin_data::structures::TerrainAdaptation::None {
                continue;
            }

            let collector = collector
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            for piece in &collector.pieces {
                let bounding_box = piece.get_structure_piece().bounding_box;

                // Match `piece.isCloseToChunk(chunkPos, 12)`
                // Validates if an expansion 12 blocks out covers the chunk borders
                if !bounding_box.intersects_raw_xz(
                    chunk_start_x - 12,
                    chunk_start_z - 12,
                    chunk_start_x + 15 + 12,
                    chunk_start_z + 15 + 12,
                ) {
                    continue;
                }

                let mut ground_level_delta = 0;

                if let Some(jigsaw_piece) = piece.as_any().downcast_ref::<crate::generation::structure::structures::jigsaw::PoolElementStructurePiece>() {
                    // Java only adds to rigids if projection is RIGID
                    if jigsaw_piece.projection == crate::generation::structure::structures::jigsaw::JigsawProjection::Rigid {
                        ground_level_delta = jigsaw_piece.ground_level_delta;
                        any_piece_bounding_box = any_piece_bounding_box.map_or(Some(bounding_box), |mut b| {
                            b.encompass(&bounding_box);
                            Some(b)
                        });

                        beardifier_structures.push(
                            crate::generation::noise::router::density_function::beardifier::BeardifierStructure {
                                bounding_box,
                                terrain_adaptation,
                                ground_level_delta,
                            },
                        );
                    }

                    for j in &jigsaw_piece.junctions {
                        let j_x = j.source_x;
                        let j_z = j.source_z;
                        // Junction bounds filter (match vanilla proximity checks)
                        if j_x > chunk_start_x - 12
                            && j_z > chunk_start_z - 12
                            && j_x < chunk_start_x + 15 + 12
                            && j_z < chunk_start_z + 15 + 12
                        {
                            beardifier_junctions.push(
                                crate::generation::noise::router::density_function::beardifier::BeardifierJunction {
                                    x: j_x,
                                    ground_y: j.source_ground_y,
                                    z: j_z,
                                },
                            );
                            let junction_box = BlockBox::from_pos(BlockPos::new(j_x, j.source_ground_y, j_z));
                            any_piece_bounding_box = any_piece_bounding_box.map_or(Some(junction_box), |mut b| {
                                b.encompass(&junction_box);
                                Some(b)
                            });
                        }
                    }
                } else {
                    any_piece_bounding_box = any_piece_bounding_box.map_or(Some(bounding_box), |mut b| {
                        b.encompass(&bounding_box);
                        Some(b)
                    });

                    beardifier_structures.push(
                        crate::generation::noise::router::density_function::beardifier::BeardifierStructure {
                            bounding_box,
                            terrain_adaptation,
                            ground_level_delta,
                        },
                    );
                }
            }
        }

        let affected_box = any_piece_bounding_box.map(|b| b.expand(24, 24, 24));

        // Passed the newly mapped beardifier structures & junctions arrays independently!
        let mut noise_sampler = ChunkNoiseGenerator::new(
            &generator.base_router.noise,
            &generator.random_config,
            DensityVolume::with_block_step(
                CHUNK_DIM as usize,
                generation_shape.height as usize,
                CHUNK_DIM as usize,
                start_x,
                i32::from(generation_shape.min_y),
                start_z,
            ),
            generation_shape,
            sampler,
            settings.aquifers_enabled,
            false,
            beardifier_structures,
            beardifier_junctions,
            affected_box,
        );

        let surface_config = SurfaceHeightSamplerBuilderOptions::new(
            generation_shape.min_y as i32,
            generation_shape.max_y() as i32,
            generation_shape.vertical_cell_block_count() as usize,
        );
        let mut surface_height_estimate_sampler = SurfaceHeightEstimateSampler::generate(
            &generator.base_router.surface_estimator,
            &surface_config,
        );
        self.populate_noise(
            generator,
            &mut noise_sampler,
            &generator.random_config.ore_random_deriver,
            &mut surface_height_estimate_sampler,
        );
        self.aquifer_sampler = noise_sampler.into_aquifer();

        self.stage = StagedChunkEnum::Noise;
    }

    /// `with_carvers` also does what the carvers stage would, the way vanilla does it.
    pub(crate) fn step_to_surface(
        &mut self,
        generator: &super::generator::VanillaGenerator,
        surface_biomes: &SurfaceBiomeNeighborhood,
        with_carvers: bool,
    ) {
        debug_assert_eq!(self.stage, StagedChunkEnum::Noise);
        let pass = if with_carvers {
            TerrainPass::SurfaceAndCarvers
        } else {
            TerrainPass::Surface
        };
        let resolver = self.block_biome_resolver(surface_biomes);
        self.run_terrain_pass(generator, Some(surface_biomes), resolver.as_ref(), pass);
        self.block_biome_ids = resolver.map_or_else(
            || surface_biomes.single_biome().into_iter().collect(),
            |resolver| resolver.collect_biomes_in_palettes(),
        );
        self.carved = with_carvers;
        self.stage = StagedChunkEnum::Surface;
    }

    /// `None` if there is only one biome to resolve.
    pub(crate) fn block_biome_resolver(
        &self,
        surface_biomes: &SurfaceBiomeNeighborhood,
    ) -> Option<CachedChunkBiomeResolver> {
        surface_biomes.single_biome().is_none().then(|| {
            CachedChunkBiomeResolver::from_neighborhood(
                surface_biomes,
                i32::from(self.bottom_y()),
                self.height(),
                self.biome_mixer_seed,
            )
        })
    }

    /// Generators without a surface stage only have the biomes of the noise.
    fn biomes_of_blocks(&self) -> &[u8] {
        if self.block_biome_ids.is_empty() {
            &self.flat_biome_map
        } else {
            &self.block_biome_ids
        }
    }

    pub fn step_to_carvers(&mut self, generator: &super::generator::VanillaGenerator) {
        debug_assert_eq!(self.stage, StagedChunkEnum::Surface);
        if !self.carved {
            self.run_terrain_pass(generator, None, None, TerrainPass::Carvers);
        }
        self.aquifer_sampler = None;

        self.prime_heightmaps();
        self.snapshot_wg_heightmaps();
        self.stage = StagedChunkEnum::Carvers;
    }

    fn run_terrain_pass(
        &mut self,
        generator: &super::generator::VanillaGenerator,
        surface_biomes: Option<&SurfaceBiomeNeighborhood>,
        resolver: Option<&CachedChunkBiomeResolver>,
        pass: TerrainPass,
    ) {
        let generation_shape = &generator.settings.shape;
        if generation_shape.height == 0 {
            return;
        }
        let surface_config = SurfaceHeightSamplerBuilderOptions::new(
            generation_shape.min_y as i32,
            generation_shape.max_y() as i32,
            generation_shape.vertical_cell_block_count() as usize,
        );
        let mut surface_height_estimate_sampler = SurfaceHeightEstimateSampler::generate(
            &generator.base_router.surface_estimator,
            &surface_config,
        );
        self.build_terrain(
            generator,
            surface_biomes,
            resolver,
            &mut surface_height_estimate_sampler,
            pass,
        );
    }

    pub fn populate_biomes(
        &mut self,
        generator: &super::generator::VanillaGenerator,
        multi_noise_sampler: &mut MultiNoiseSampler,
    ) {
        crate::biome::reset_last_biome_leaf();
        let start_block_x = start_block_x(self.x);
        let start_block_z = start_block_z(self.z);

        let start_biome_x = biome_coords::from_block(start_block_x);
        let start_biome_z = biome_coords::from_block(start_block_z);

        match generator.biome_supplier {
            crate::biome::ActiveBiomeSupplier::Fixed(fixed) => {
                self.flat_biome_map.fill(fixed.biome.id);
            }
            crate::biome::ActiveBiomeSupplier::End(end) => {
                let biome = end.biome(start_biome_x, 0, start_biome_z, multi_noise_sampler);
                self.flat_biome_map.fill(biome.id);
            }
            crate::biome::ActiveBiomeSupplier::MultiNoise(multi) => {
                let min_y = self.bottom_y();
                let bottom_section = section_coords::block_to_section(min_y as i32);
                let top_section =
                    section_coords::block_to_section(min_y as i32 + self.height() as i32 - 1);
                let min_biome_y = biome_coords::from_block(min_y as i32);

                let biome_step = biome_coords::to_block(1);
                multi_noise_sampler.fill_volume(DensityVolume::new(
                    biome_coords::from_block(CHUNK_DIM as i32) as usize,
                    biome_coords::from_block(self.height() as i32) as usize,
                    biome_coords::from_block(CHUNK_DIM as i32) as usize,
                    start_block_x,
                    min_y as i32,
                    start_block_z,
                    biome_step,
                    biome_step,
                    biome_step,
                ));

                let mut lookup = multi.chunk_lookup();
                let biomes_per_section = biome_coords::from_block(CHUNK_DIM as i32);
                for i in bottom_section..=top_section {
                    let start_block_y = section_coords::section_to_block(i);
                    let start_biome_y = biome_coords::from_block(start_block_y);
                    for x in 0..biomes_per_section {
                        for y in 0..biomes_per_section {
                            for z in 0..biomes_per_section {
                                let climate = multi_noise_sampler.sample(
                                    start_biome_x + x,
                                    start_biome_y + y,
                                    start_biome_z + z,
                                );
                                let column = (x * biomes_per_section + z) as usize;
                                let biome = lookup.biome(column, &climate);
                                let index = self.local_biome_pos_to_biome_index(
                                    x,
                                    start_biome_y + y - min_biome_y,
                                    z,
                                );
                                self.flat_biome_map[index] = biome.id;
                            }
                        }
                    }
                }
            }
        }
    }

    pub fn populate_noise(
        &mut self,
        generator: &super::generator::VanillaGenerator,
        noise_sampler: &mut ChunkNoiseGenerator,
        ore_random_deriver: &XoroshiroSplitter,
        surface_height_estimate_sampler: &mut SurfaceHeightEstimateSampler,
    ) {
        let air_above_y = noise_sampler.air_above_y(surface_height_estimate_sampler);
        let volume = noise_sampler.volume_below_open_sky(air_above_y);
        let densities = noise_sampler.sample_density_in(&volume);

        for z in 0..volume.size_z {
            let block_z = volume.block_z(z);
            for x in 0..volume.size_x {
                let block_x = volume.block_x(x);
                // Most of a column is stone, so blocks are written a run at a time.
                let mut run: Option<(&BlockState, i32)> = None;
                let mut run_bottom = i32::MAX;
                let column_start = volume.index_unchecked(x, 0, z);
                let mut below = volume.size_y;
                while below > 0 {
                    let top = below - 1;
                    let block_y = volume.block_y(top);
                    let index = column_start + top;
                    let density = densities.density[index];
                    let mut schedule_fluid_update = false;
                    below = top;
                    let block_state = if density > 0.0 && !densities.has_veins() {
                        below -= solid_blocks_at_end(&densities.density[column_start..index]);
                        generator.default_block
                    } else if density <= 0.0 && block_y > air_above_y {
                        // Open sky is most of a chunk. Noise is the first stage to place blocks,
                        // so the air is already there.
                        continue;
                    } else {
                        let (block_state, is_fluid_unsettled) = noise_sampler
                            .sample_block_state_with_fluid_update(
                                ore_random_deriver,
                                &Vector3::new(block_x, block_y, block_z),
                                density,
                                densities.vein_sample(index).as_ref(),
                                surface_height_estimate_sampler,
                            );
                        schedule_fluid_update = is_fluid_unsettled;
                        block_state.unwrap_or(generator.default_block)
                    };
                    if block_state.id == BlockStateId::AIR {
                        continue;
                    }
                    if let Some((state, top)) = run
                        && (state.id != block_state.id || block_y != run_bottom - 1)
                    {
                        self.fill_column(block_x, block_z, run_bottom, top, state);
                        run = None;
                    }
                    if run.is_none() {
                        run = Some((block_state, block_y));
                    }
                    run_bottom = volume.block_y(below);
                    if schedule_fluid_update && block_state.is_liquid() {
                        self.mark_for_post_processing(BlockPos::new(block_x, block_y, block_z));
                    }
                }
                if let Some((state, top)) = run {
                    self.fill_column(block_x, block_z, run_bottom, top, state);
                }
            }
        }
    }

    /// Without `original_mobs` only those of a plugin's generator spawn.
    pub fn spawn_mobs<T: GenerationCache>(
        cache: &mut T,
        block_registry: &dyn WorldPortalExt,
        original_mobs: bool,
    ) {
        let chunk = cache.get_center_chunk();
        if chunk.stage >= StagedChunkEnum::Spawn {
            return;
        }
        debug_assert_eq!(chunk.stage, StagedChunkEnum::Lighting);

        let biome = cache.get_biome_for_terrain_gen(
            section_to_block(chunk.x),
            chunk.bottom_y() as i32 + chunk.height() as i32 - 1,
            section_to_block(chunk.z),
        );
        let x = chunk.x;
        let z = chunk.z;

        if original_mobs {
            let animals = block_registry.spawn_mobs_for_chunk_generation(cache, biome, x, z);
            for animal in animals {
                cache.add_entity(animal);
            }
        }
        for nbt in cache.get_center_chunk_mut().take_initial_entities() {
            cache.add_structure_entity(block_registry, nbt, true);
        }

        cache.get_center_chunk_mut().stage = StagedChunkEnum::Spawn;
    }

    #[must_use]
    pub fn get_terrain_gen_biome_id(&self, x: i32, y: i32, z: i32) -> u8 {
        let biome_pos = self.get_terrain_gen_biome_pos(x, y, z);

        self.get_biome_id(biome_pos.x, biome_pos.y, biome_pos.z)
    }

    #[must_use]
    pub(crate) fn get_terrain_gen_biome_pos(&self, x: i32, y: i32, z: i32) -> Vector3<i32> {
        biome::get_biome_blend(
            self.bottom_y(),
            self.height(),
            self.biome_mixer_seed,
            x,
            y,
            z,
        )
    }

    pub(crate) fn blend_biome<B: Copy + PartialEq>(
        &self,
        x: i32,
        y: i32,
        z: i32,
        biome_at: impl Fn(Vector3<i32>) -> B,
    ) -> B {
        let (bottom_y, height) = (self.bottom_y(), self.height());
        biome::blend_biome(bottom_y, height, self.biome_mixer_seed, x, y, z, biome_at)
    }

    pub(crate) fn get_terrain_gen_biome_id_from_neighborhood(
        &self,
        surface_biomes: &SurfaceBiomeNeighborhood,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<u8> {
        let biome_pos = self.get_terrain_gen_biome_pos(x, y, z);

        if biome_pos.x >> 2 == self.x && biome_pos.z >> 2 == self.z {
            return Some(self.get_biome_id(biome_pos.x, biome_pos.y, biome_pos.z));
        }

        surface_biomes.get_biome_id(biome_pos.x, biome_pos.y, biome_pos.z)
    }

    #[must_use]
    pub fn get_terrain_gen_biome(&self, x: i32, y: i32, z: i32) -> &'static Biome {
        Biome::from_id(self.get_terrain_gen_biome_id(x, y, z)).unwrap_or(&Biome::PLAINS)
    }

    /// Places the structure pieces that reach into the center chunk, without decorating it.
    pub fn generate_structures<T: GenerationCache>(
        cache: &mut T,
        block_registry: &dyn WorldPortalExt,
        random_config: &GlobalRandomConfig,
    ) {
        let (center_x, center_z) = {
            let chunk = cache.get_center_chunk();
            (chunk.x, chunk.z)
        };
        let start_block_x = chunk_pos::start_block_x(center_x);
        let start_block_z = chunk_pos::start_block_z(center_z);
        let population_seed =
            WorldgenRandom::get_population_seed(random_config.seed, start_block_x, start_block_z);
        let mut random = RandomGenerator::Worldgen(WorldgenRandom::from_seed(population_seed));
        for step in 0..11 {
            Self::generate_structure_step(
                cache,
                block_registry,
                step,
                population_seed,
                &mut random,
            );
        }
    }

    pub fn generate_features_and_structure<T: GenerationCache>(
        cache: &mut T,
        block_registry: &dyn WorldPortalExt,
        random_config: &GlobalRandomConfig,
        decoration: &Decoration,
    ) {
        let (center_x, center_z, min_y, generation_min_y, generation_height) = {
            let chunk = cache.get_center_chunk();
            (
                chunk.x,
                chunk.z,
                chunk.bottom_y() as i32,
                chunk.generation_bottom_y(),
                chunk.generation_height(),
            )
        };

        // Vanilla gathers every biome stored in the 3x3 chunk neighborhood before selecting the
        // globally ordered feature set. A feature that no block here has a biome for places
        // nothing, but it can leave a gaussian for the next one.
        let mut possible_biomes = Vec::new();
        if matches!(decoration, Decoration::BiomesOfDimension) {
            for chunk_x in center_x - 1..=center_x + 1 {
                for chunk_z in center_z - 1..=center_z + 1 {
                    if let Some(chunk) = cache.get_chunk(chunk_x, chunk_z) {
                        for &biome_id in chunk.biomes_of_blocks() {
                            if !possible_biomes.contains(&biome_id) {
                                possible_biomes.push(biome_id);
                            }
                        }
                    }
                }
            }
        }

        let start_block_x = chunk_pos::start_block_x(center_x);
        let start_block_z = chunk_pos::start_block_z(center_z);
        let origin_pos = BlockPos::new(start_block_x, min_y, start_block_z);

        let population_seed =
            WorldgenRandom::get_population_seed(random_config.seed, start_block_x, start_block_z);

        for chunk_x in center_x - 1..=center_x + 1 {
            for chunk_z in center_z - 1..=center_z + 1 {
                if let Some(chunk) = cache.get_chunk_mut(chunk_x, chunk_z)
                    && chunk.flat_surface_wg_height_map[0] == i16::MIN
                {
                    chunk.prime_heightmaps();
                    chunk.snapshot_wg_heightmaps();
                }
            }
        }

        let mut random = RandomGenerator::Worldgen(WorldgenRandom::from_seed(population_seed));
        for step in 0..11 {
            Self::generate_structure_step(
                cache,
                block_registry,
                step,
                population_seed,
                &mut random,
            );

            let selected = match decoration {
                Decoration::BiomesOfDimension => select_features(&possible_biomes, step),
                Decoration::SingleBiome {
                    features_per_step, ..
                } => features_per_step
                    .get(step)
                    .map(|features| features.iter().copied().enumerate().collect())
                    .unwrap_or_default(),
            };

            for (global_index, feature_enum) in selected {
                if let Some(feature) = PLACED_FEATURES.get(&feature_enum) {
                    random.set_feature_seed(population_seed, global_index as u64, step as u64);
                    feature.generate(
                        cache,
                        block_registry,
                        generation_min_y,
                        generation_height,
                        feature_enum,
                        &mut random,
                        origin_pos,
                    );
                }
            }
        }
        if let Decoration::SingleBiome { fill_layers, .. } = decoration {
            for layer in fill_layers {
                layer.generate(cache, origin_pos);
            }
        }

        cache.get_center_chunk_mut().stage = StagedChunkEnum::Features;
    }

    fn generate_structure_step<T: GenerationCache>(
        cache: &mut T,
        block_registry: &dyn WorldPortalExt,
        step: usize,
        population_seed: u64,
        random: &mut RandomGenerator,
    ) {
        static STRUCTURES_PER_STEP: LazyLock<[Vec<StructureKeys>; 11]> = LazyLock::new(|| {
            let mut steps: [Vec<StructureKeys>; 11] = Default::default();
            for name in StructureKeys::all_names() {
                if let Some(key) = StructureKeys::from_name(name) {
                    let s = Structure::get(&key);
                    steps[s.step.ordinal()].push(key);
                }
            }
            steps
        });

        let (center_x, center_z) = {
            let center_chunk = cache.get_center_chunk();
            (center_chunk.x, center_chunk.z)
        };

        let structures = &STRUCTURES_PER_STEP[step];
        for (index, &structure_key) in structures.iter().enumerate() {
            let mut tasks = Vec::new();
            {
                let center_chunk = cache.get_center_chunk();

                let mut add = |collector: &Arc<Mutex<StructurePiecesCollector>>| {
                    if !tasks.iter().any(|task| Arc::ptr_eq(task, collector)) {
                        tasks.push(collector.clone());
                    }
                };
                for (id, collector) in &center_chunk.structure_references {
                    if *id == structure_key {
                        add(collector);
                    }
                }
                if let Some(instance) = center_chunk.structure_starts.get(&structure_key) {
                    add(match instance {
                        StructureInstance::Start(position) => &position.collector,
                        StructureInstance::Reference(collector) => collector,
                    });
                }

                let start_x = chunk_pos::start_block_x(center_x);
                let start_z = chunk_pos::start_block_z(center_z);
                let end_x = start_x + 15;
                let end_z = start_z + 15;

                let radius = 8;
                for dx in -radius..=radius {
                    for dz in -radius..=radius {
                        if dx == 0 && dz == 0 {
                            continue;
                        }

                        let neighbor_x = center_x + dx;
                        let neighbor_z = center_z + dz;

                        if let Some(neighbor) = cache.try_get_proto_chunk(neighbor_x, neighbor_z) {
                            for (id, instance) in &neighbor.structure_starts {
                                if *id == structure_key
                                    && let StructureInstance::Start(pos) = instance
                                    && pos
                                        .get_bounding_box()
                                        .intersects_raw_xz(start_x, start_z, end_x, end_z)
                                {
                                    add(&pos.collector);
                                }
                            }
                        }
                    }
                }
            }

            if tasks.is_empty() {
                continue;
            }

            random.set_feature_seed(population_seed, index as u64, step as u64);
            cache.get_center_chunk_mut().placing_structure = Some(structure_key);
            for collector_arc in tasks {
                let mut collector = collector_arc
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                collector.generate_in_chunk(cache, block_registry, random);
            }
            cache.get_center_chunk_mut().placing_structure = None;
        }
    }

    /// Returns every biome allowed by at least one structure in the set.
    #[must_use]
    pub fn get_allowed_biomes(set: &StructureSet) -> Vec<u16> {
        let mut allowed_biomes = Vec::new();
        for entry in set.structures {
            allowed_biomes.extend_from_slice(&Self::structure_biomes(entry.structure));
        }
        allowed_biomes
    }

    /// The biomes a structure may start in (vanilla `Structure.biomes()`).
    #[must_use]
    pub fn structure_biomes(key: StructureKeys) -> Ids {
        let structure = Structure::get(&key);
        get_tag_ids(
            RegistryKey::WorldgenBiome,
            structure
                .biomes
                .strip_prefix('#')
                .unwrap_or(structure.biomes),
        )
        .unwrap_or_default()
    }

    /// Returns the deterministic weighted fallback order for structures in a set.
    pub(crate) fn weighted_structure_order(
        entries: &[WeightedEntry],
        seed: u64,
        chunk_x: i32,
        chunk_z: i32,
    ) -> Vec<WeightedEntry> {
        let mut candidates = entries.to_vec();
        let large_feature_seed = get_large_feature_seed(seed, chunk_x, chunk_z);
        let mut random = LegacyRand::from_seed(large_feature_seed);
        let mut total_weight: u32 = candidates.iter().map(|entry| entry.weight).sum();
        let mut ordered = Vec::with_capacity(candidates.len());

        while !candidates.is_empty() {
            let mut roll = random.next_bounded_i32(total_weight as i32);
            let mut selected_idx = 0;

            for (index, entry) in candidates.iter().enumerate() {
                roll -= entry.weight as i32;
                if roll < 0 {
                    selected_idx = index;
                    break;
                }
            }

            let selected = candidates.remove(selected_idx);
            total_weight -= selected.weight;
            ordered.push(selected);
        }

        ordered
    }

    /// Creates the structure starts owned by this chunk.
    pub fn set_structure_starts(&mut self, generator: &super::generator::VanillaGenerator) {
        generator.with_structure_context(|ctx| self.set_structure_starts_in(ctx));
    }

    /// Creates the structure starts owned by this chunk in `ctx`'s terrain and biomes.
    pub fn set_structure_starts_in(&mut self, ctx: StructureContext<'_>) {
        debug_assert_eq!(self.stage, StagedChunkEnum::Biomes);
        let StructureContext {
            state,
            heights,
            starts,
            enabled_sets,
            height_sampler,
            biomes,
        } = ctx;
        let calculator = &state.calculator;
        let seed = calculator.seed;

        // Attempts to create and store the selected structure start in this chunk.
        let mut try_set_start = |chunk: &mut Self, key: StructureKeys| {
            let start = starts.get_or_compute(key, chunk.x, chunk.z, || {
                let context = StructureGeneratorContext::new(
                    seed,
                    chunk.x,
                    chunk.z,
                    heights,
                    Some(&mut *height_sampler),
                )
                .with_key(key);
                lazily_generate_structure(&key, Structure::get(&key), context, &mut *biomes)
            });
            let Some(start) = start else {
                return false;
            };
            chunk
                .structure_starts
                .insert(key, StructureInstance::Start(start));
            true
        };

        for (i, set) in StructureSet::ALL.iter().enumerate() {
            if !enabled_sets.contains(&i) {
                continue;
            }

            if !should_generate_structure(&set.placement, calculator, self.x, self.z, &state.cache)
            {
                continue;
            }

            if let [entry] = set.structures {
                try_set_start(self, entry.structure);
                continue;
            }

            for entry in Self::weighted_structure_order(set.structures, seed as u64, self.x, self.z)
            {
                if try_set_start(self, entry.structure) {
                    break;
                }
            }
        }
        self.stage = StagedChunkEnum::StructureStart;
    }

    /// Every `wanted` structure start, from this chunk or up to 8 chunks away, that reaches
    /// into the chunk at `chunk_x`, `chunk_z`.
    #[expect(clippy::too_many_lines)]
    pub(crate) fn structure_references_in_chunk(
        ctx: StructureContext<'_>,
        chunk_x: i32,
        chunk_z: i32,
        wanted: impl Fn(StructureKeys) -> bool,
    ) -> Vec<(StructureKeys, Arc<Mutex<StructurePiecesCollector>>)> {
        let StructureContext {
            state,
            heights,
            starts,
            enabled_sets,
            height_sampler,
            biomes,
        } = ctx;
        let calculator = &state.calculator;
        let seed = calculator.seed;

        let start_x = chunk_pos::start_block_x(chunk_x);
        let start_z = chunk_pos::start_block_z(chunk_z);
        let end_x = start_x + 15;
        let end_z = start_z + 15;

        let mut references = Vec::new();
        let mut candidate_chunks = Vec::with_capacity(4);

        for (set_index, set) in StructureSet::ALL.iter().enumerate() {
            if !enabled_sets.contains(&set_index)
                || !set.structures.iter().any(|entry| wanted(entry.structure))
            {
                continue;
            }

            candidate_chunks.clear();

            match &set.placement.placement_type {
                StructurePlacementType::RandomSpread(spread) => {
                    let min_rx = puffkin_util::math::floor_div(chunk_x - 8, spread.spacing);
                    let max_rx = puffkin_util::math::floor_div(chunk_x + 8, spread.spacing);
                    let min_rz = puffkin_util::math::floor_div(chunk_z - 8, spread.spacing);
                    let max_rz = puffkin_util::math::floor_div(chunk_z + 8, spread.spacing);

                    for rx in min_rx..=max_rx {
                        for rz in min_rz..=max_rz {
                            let (cx, cz) =
                                crate::generation::structure::placement::get_structure_chunk_in_region(
                                    spread,
                                    seed,
                                    rx,
                                    rz,
                                    set.placement.salt,
                                );
                            if (cx - chunk_x).abs() <= 8 && (cz - chunk_z).abs() <= 8 {
                                candidate_chunks.push((cx, cz));
                            }
                        }
                    }
                }
                StructurePlacementType::ConcentricRings(placement) => {
                    state.cache.collect_strongholds_in_range(
                        seed,
                        placement,
                        chunk_x,
                        chunk_z,
                        8,
                        &mut candidate_chunks,
                    );
                }
            }

            for &(candidate_chunk_x, candidate_chunk_z) in &candidate_chunks {
                if !should_generate_structure(
                    &set.placement,
                    calculator,
                    candidate_chunk_x,
                    candidate_chunk_z,
                    &state.cache,
                ) {
                    continue;
                }

                let entries = if set.structures.len() == 1 {
                    set.structures.to_vec()
                } else {
                    Self::weighted_structure_order(
                        set.structures,
                        seed as u64,
                        candidate_chunk_x,
                        candidate_chunk_z,
                    )
                };

                for entry in entries {
                    let structure = Structure::get(&entry.structure);

                    // A structure's placement depends only on its start chunk and the
                    // world seed, so cache it: otherwise every surrounding chunk whose
                    // references overlap it would re-run the (expensive) jigsaw
                    // expansion. `context` is only built on a cache miss.
                    let start_data = starts.get_or_compute(
                        entry.structure,
                        candidate_chunk_x,
                        candidate_chunk_z,
                        || {
                            let context = StructureGeneratorContext::new(
                                seed,
                                candidate_chunk_x,
                                candidate_chunk_z,
                                heights,
                                Some(&mut *height_sampler),
                            )
                            .with_key(entry.structure);
                            lazily_generate_structure(
                                &entry.structure,
                                structure,
                                context,
                                &mut *biomes,
                            )
                        },
                    );

                    if let Some(start_data) = start_data {
                        if wanted(entry.structure)
                            && start_data
                                .get_adjusted_bounding_box(&entry.structure)
                                .intersects_raw_xz(start_x, start_z, end_x, end_z)
                        {
                            let start = Vector2::new(candidate_chunk_x, candidate_chunk_z);
                            references.push((entry.structure, start, start_data.collector));
                        }
                        break;
                    }
                }
            }
        }

        Self::in_placement_order(references)
    }

    /// Vanilla keeps the starts of each structure in a set, so overlapping ones are placed in
    /// the order of that set.
    fn in_placement_order<T>(
        mut references: Vec<(StructureKeys, Vector2<i32>, T)>,
    ) -> Vec<(StructureKeys, T)> {
        references.sort_by_key(|(_, start, _)| (start.x, start.y));
        let mut ordered = Vec::with_capacity(references.len());
        while let Some(&(key, ..)) = references.first() {
            let same = references.iter().filter(|reference| reference.0 == key);
            for start in vanilla_order(same.map(|reference| reference.1)) {
                let index = references
                    .iter()
                    .position(|reference| (reference.0, reference.1) == (key, start));
                ordered.extend(index.map(|index| (key, references.remove(index).2)));
            }
        }
        ordered
    }

    /// Adds references to nearby structure starts that intersect this chunk.
    pub fn set_structure_references(&mut self, generator: &super::generator::VanillaGenerator) {
        generator.with_structure_context(|ctx| self.set_structure_references_in(ctx));
    }

    /// Adds references to nearby structure starts in `ctx` that intersect this chunk.
    pub fn set_structure_references_in(&mut self, ctx: StructureContext<'_>) {
        debug_assert_eq!(self.stage, StagedChunkEnum::StructureStart);
        let references = Self::structure_references_in_chunk(ctx, self.x, self.z, |_| true);

        for (key, pos) in references {
            self.structure_starts
                .entry(key)
                .or_insert_with(|| StructureInstance::Reference(pos.clone()));
            self.structure_references.push((key, pos));
        }

        self.stage = StagedChunkEnum::StructureReferences;
    }

    const fn start_cell_x(&self, horizontal_cell_block_count: i32) -> i32 {
        self.start_block_x() / horizontal_cell_block_count
    }

    const fn start_cell_z(&self, horizontal_cell_block_count: i32) -> i32 {
        self.start_block_z() / horizontal_cell_block_count
    }

    const fn start_block_x(&self) -> i32 {
        start_block_x(self.x)
    }

    const fn start_block_z(&self) -> i32 {
        start_block_z(self.z)
    }
}

with_avx2! {
    /// How many of the last densities in a row are solid.
    fn solid_blocks_at_end(densities: &[f32]) -> usize {
        let (rest, chunks) = densities.as_rchunks::<8>();
        let mut solid = 0;
        for chunk in chunks.iter().rev() {
            if chunk.iter().filter(|&&density| density > 0.0).count() < chunk.len() {
                return solid + chunk.iter().rev().take_while(|&&density| density > 0.0).count();
            }
            solid += chunk.len();
        }
        solid + rest.iter().rev().take_while(|&&density| density > 0.0).count()
    }
}

impl BlockAccessor for ProtoChunk {
    fn get_block(&self, position: &BlockPos) -> &'static Block {
        self.get_block_state(&position.0).to_block()
    }

    fn get_block_state(&self, position: &BlockPos) -> &'static BlockState {
        self.get_block_state(&position.0).to_state()
    }

    fn get_block_state_id(&self, position: &BlockPos) -> BlockStateId {
        self.get_block_state(&position.0)
    }

    fn get_block_and_state(&self, position: &BlockPos) -> (&'static Block, &'static BlockState) {
        let id = self.get_block_state(&position.0);
        BlockState::from_id_with_block(id)
    }
}

impl GenerationCache for ProtoChunk {
    fn contains_feature_position(&self, pos: BlockPos) -> bool {
        pos.0.x >> 4 == self.x
            && pos.0.z >> 4 == self.z
            && (0..i32::from(self.height())).contains(&(pos.0.y - i32::from(self.bottom_y())))
    }

    fn get_center_chunk_mut(&mut self) -> &mut ProtoChunk {
        self
    }
    fn get_center_chunk(&self) -> &ProtoChunk {
        self
    }
    fn get_chunk_mut(&mut self, cx: i32, cz: i32) -> Option<&mut ProtoChunk> {
        (cx == self.x && cz == self.z).then_some(self)
    }
    fn get_chunk(&self, cx: i32, cz: i32) -> Option<&ProtoChunk> {
        (cx == self.x && cz == self.z).then_some(self)
    }
    fn try_get_proto_chunk(&self, cx: i32, cz: i32) -> Option<&ProtoChunk> {
        self.get_chunk(cx, cz)
    }
    fn get_block_state(&self, pos: &Vector3<i32>) -> BlockStateId {
        Self::get_block_state(self, pos)
    }
    fn get_fluid_and_fluid_state(&self, pos: &Vector3<i32>) -> (&'static Fluid, FluidState) {
        Fluid::fluid_state_of(GenerationCache::get_block_state(self, pos))
    }
    fn set_known_shape(&mut self, pos: &Vector3<i32>, block_state: &BlockState) {
        Self::set_block_state(self, pos.x, pos.y, pos.z, block_state);
    }
    fn add_block_entity(&mut self, _pos: &Vector3<i32>, nbt: NbtCompound) {
        self.add_block_entity(nbt);
    }
    fn top_motion_blocking_block_height_exclusive(&self, x: i32, z: i32) -> i32 {
        Self::top_motion_blocking_block_height_exclusive(self, x, z)
    }
    fn top_motion_blocking_block_no_leaves_height_exclusive(&self, x: i32, z: i32) -> i32 {
        Self::top_motion_blocking_block_no_leaves_height_exclusive(self, x, z)
    }
    fn get_top_y(&self, heightmap: &HeightMap, x: i32, z: i32) -> i32 {
        Self::get_top_y(self, heightmap, x, z)
    }
    fn top_block_height_exclusive(&self, x: i32, z: i32) -> i32 {
        Self::top_block_height_exclusive(self, x, z)
    }
    fn top_block_wg_height_exclusive(&self, x: i32, z: i32) -> i32 {
        Self::top_block_wg_height_exclusive(self, x, z)
    }
    fn ocean_floor_height_exclusive(&self, x: i32, z: i32) -> i32 {
        Self::ocean_floor_height_exclusive(self, x, z)
    }
    fn ocean_floor_wg_height_exclusive(&self, x: i32, z: i32) -> i32 {
        Self::ocean_floor_wg_height_exclusive(self, x, z)
    }
    fn is_air(&self, local_pos: &Vector3<i32>) -> bool {
        self.is_air(local_pos)
    }
    fn get_sky_light_level(&self, pos: &BlockPos) -> u8 {
        proto_light::<SkyLightProvider>(self, pos)
    }
    fn get_block_light_level(&self, pos: &BlockPos) -> u8 {
        proto_light::<BlockLightProvider>(self, pos)
    }
    fn get_biome_for_terrain_gen(&self, x: i32, y: i32, z: i32) -> &'static Biome {
        let biome_pos = self.get_terrain_gen_biome_pos(x, y, z);
        Self::get_biome(self, biome_pos.x, biome_pos.y, biome_pos.z)
    }
    fn get_blending_data(
        &self,
        _cx: i32,
        _cz: i32,
    ) -> Option<&crate::generation::blender::blending_data::BlendingData> {
        None
    }
    fn get_sea_level(&self) -> i32 {
        Self::get_sea_level(self)
    }
}

/// The position in the data of an entity.
pub(crate) fn entity_position(nbt: &NbtCompound) -> Option<BlockPos> {
    let pos = nbt.get_list("Pos")?;
    let coordinate = |index: usize| Some(pos.get(index)?.extract_double()?.floor() as i32);
    Some(BlockPos::new(
        coordinate(0)?,
        coordinate(1)?,
        coordinate(2)?,
    ))
}
