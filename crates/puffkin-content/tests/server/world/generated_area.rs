//! Generates small areas for the comparison with vanilla. The example `world_sweep` uses this too.

use std::collections::{BTreeSet, HashMap};
use std::error::Error;
use std::sync::Arc;

use puffkin_blocks::registry::default_registry;
use puffkin_config::lighting::LightingEngineConfig;
use puffkin_core::block::registry::BlockRegistry;
use puffkin_data::dimension::Dimension;
use puffkin_data::{Block, BlockDirection, BlockState, BlockStateId, biome::Biome};
use puffkin_nbt::compound::NbtCompound;
use puffkin_util::math::position::BlockPos;
use puffkin_util::world_seed::Seed;
use puffkin_world::ProtoChunk;
use puffkin_world::chunk_system::{Cache, Chunk, StagedChunkEnum};
use puffkin_world::generation::generator::WorldGenerator;
use puffkin_world::generation::proto_chunk::GenerationCache;
use puffkin_world::level::Level;
use puffkin_world::tick::ScheduledTick;
use puffkin_world::world::{BlockAccessor, ShapeUpdateLevel, WorldPortalExt};
use puffkin_world::world_info::{BiomeSource, Generator, GeneratorSettings, WorldPreset};

struct Blocks(Arc<BlockRegistry>);

impl WorldPortalExt for Blocks {
    fn can_place_at(
        &self,
        block: &Block,
        state: &BlockState,
        accessor: &dyn BlockAccessor,
        pos: &BlockPos,
    ) -> bool {
        self.0
            .can_place_at(None, None, accessor, None, block, state, pos, None, None)
    }

    fn update_shape(
        &self,
        level: &dyn ShapeUpdateLevel,
        state_id: BlockStateId,
        pos: &BlockPos,
        direction: BlockDirection,
        neighbor_pos: &BlockPos,
        neighbor_state_id: BlockStateId,
    ) -> BlockStateId {
        self.0.get_state_for_neighbor_update(
            level,
            None,
            state_id.to_block(),
            state_id,
            pos,
            direction,
            neighbor_pos,
            neighbor_state_id,
        )
    }

    fn spawn_mobs_for_chunk_generation(
        &self,
        _cache: &dyn GenerationCache,
        _biome: &'static Biome,
        _chunk_x: i32,
        _chunk_z: i32,
    ) -> Vec<NbtCompound> {
        Vec::new()
    }
}

/// The dimension and the settings of the worlds that vanilla records. `flat_<preset>` is a
/// superflat world and `biome_<biome>` one with a single biome.
pub fn world_of(kind: &str) -> Result<(Dimension, Option<Generator>), Box<dyn Error>> {
    let generator = |generator_type: &str, settings: &str, biome_source| Generator {
        settings: Some(GeneratorSettings::Reference(settings.into())),
        biome_source,
        generator_type: format!("minecraft:{generator_type}"),
    };
    let generator = match kind {
        "nether" => return Ok((Dimension::THE_NETHER, None)),
        "end" => return Ok((Dimension::THE_END, None)),
        "overworld" => None,
        "amplified" | "large_biomes" => Some(generator("noise", kind, None)),
        "flat" => WorldPreset::from_name(kind)
            .and_then(|mut preset| preset.dimensions.remove("minecraft:overworld"))
            .map(|dimension| dimension.generator),
        _ => {
            if let Some(preset) = kind.strip_prefix("flat_") {
                Some(generator("flat", preset, None))
            } else if let Some(biome) = kind.strip_prefix("biome_") {
                let source = BiomeSource::Fixed {
                    biome: format!("minecraft:{biome}"),
                    biome_type: "minecraft:fixed".into(),
                };
                Some(generator("noise", "minecraft:overworld", Some(source)))
            } else {
                return Err(format!("unknown kind {kind}").into());
            }
        }
    };
    Ok((Dimension::OVERWORLD, generator))
}

/// An area of a world, generated in the order that Soulshale's `WorldSweep` uses: the features of every chunk of
/// the area and one ring around it, z in the outer loop.
pub struct GeneratedArea {
    generator: Arc<WorldGenerator>,
    portal: Box<dyn WorldPortalExt>,
    chunks: HashMap<(i32, i32), Chunk>,
}

impl GeneratedArea {
    pub fn new(kind: &str, seed: i64) -> Result<Self, Box<dyn Error>> {
        let (dimension, settings) = world_of(kind)?;
        let generator =
            Level::configured_generator(Seed(seed as u64), dimension, settings.as_ref());
        Ok(Self::with_portal(
            generator,
            Box::new(Blocks(default_registry())),
        ))
    }

    pub fn with_portal(generator: Arc<WorldGenerator>, portal: Box<dyn WorldPortalExt>) -> Self {
        Self {
            generator,
            portal,
            chunks: HashMap::new(),
        }
    }

    /// Runs one stage of a chunk with the `radius` around it, which has to be there.
    fn advance(&mut self, x: i32, z: i32, radius: i32, stage: StagedChunkEnum) {
        let mut cache = Cache::new(x - radius, z - radius, radius * 2 + 1);
        for chunk_x in x - radius..=x + radius {
            for chunk_z in z - radius..=z + radius {
                let chunk = self.chunks.remove(&(chunk_x, chunk_z)).unwrap_or_else(|| {
                    Chunk::Proto(Box::new(ProtoChunk::new(chunk_x, chunk_z, &self.generator)))
                });
                cache.chunks.push(chunk);
            }
        }
        cache.advance(
            stage,
            &self.generator,
            self.portal.as_ref(),
            &LightingEngineConfig::Default,
        );
        for chunk in cache.chunks {
            let Chunk::Proto(proto) = &chunk else {
                continue;
            };
            self.chunks.insert((proto.x, proto.z), chunk);
        }
    }

    pub fn proto(&self, x: i32, z: i32) -> Result<&ProtoChunk, Box<dyn Error>> {
        match self.chunks.get(&(x, z)) {
            Some(Chunk::Proto(chunk)) => Ok(chunk),
            _ => Err(format!("chunk {x} {z} was not generated").into()),
        }
    }

    pub fn generate(&mut self, x0: i32, z0: i32, size: i32) {
        for (stage, ring) in [
            (StagedChunkEnum::Biomes, 3),
            (StagedChunkEnum::StructureStart, 3),
            (StagedChunkEnum::StructureReferences, 3),
            (StagedChunkEnum::Noise, 2),
            (StagedChunkEnum::Surface, 2),
            (StagedChunkEnum::Carvers, 2),
            (StagedChunkEnum::Features, 1),
        ] {
            self.advance_all(x0, z0, size, ring, stage);
        }
    }

    /// Runs one stage of all chunks in the area and `ring` chunks around it.
    pub fn advance_all(&mut self, x0: i32, z0: i32, size: i32, ring: i32, stage: StagedChunkEnum) {
        let radius = stage.get_direct_radius();
        for z in z0 - ring..z0 + size + ring {
            for x in x0 - ring..x0 + size + ring {
                self.advance(x, z, radius, stage);
            }
        }
    }
}

/// The number of entries and the hash over their values, like the recorder counts them.
fn count_and_hash(entries: impl Iterator<Item = Vec<i64>>) -> (i64, i64) {
    entries.fold((0, 0), |(count, hash), values| {
        let hash = values.into_iter().fold(hash, |hash: i64, value| {
            hash.wrapping_mul(31).wrapping_add(value)
        });
        (count + 1, hash)
    })
}

/// Vanilla `ProtoChunk.packOffsetCoordinates`.
const fn packed_offset(pos: &BlockPos) -> i32 {
    (pos.0.x & 15) | (pos.0.y & 15) << 4 | (pos.0.z & 15) << 8
}

/// What the recorder hashes of each tick. Vanilla only keeps the first one of a kind and position.
fn tick_values<T: 'static>(
    ticks: &[ScheduledTick<&'static T>],
    name: impl Fn(&T) -> &str,
) -> Vec<Vec<i64>> {
    let mut scheduled = BTreeSet::new();
    let mut values = Vec::new();
    for tick in ticks {
        let name = format!("minecraft:{}", name(tick.value));
        let name_hash = name.bytes().fold(0i32, |hash, byte| {
            hash.wrapping_mul(31).wrapping_add(byte.into())
        });
        let pos = tick.position.0;
        if scheduled.insert((name, pos.x, pos.y, pos.z)) {
            let priority = tick.priority as i32;
            values.push(
                [name_hash, pos.x, pos.y, pos.z, priority]
                    .map(i64::from)
                    .to_vec(),
            );
        }
    }
    values
}

/// The marks for post-processing of each section, then the block ticks and the fluid ticks.
pub fn marks_and_ticks(chunk: &ProtoChunk) -> Vec<(i64, i64)> {
    let marks = (0..i32::from(chunk.height()) / 16).map(|section| {
        count_and_hash(
            chunk
                .post_processing
                .iter()
                .filter(|pos| (pos.0.y - i32::from(chunk.bottom_y())) / 16 == section)
                .map(|pos| vec![packed_offset(pos).into()]),
        )
    });
    let ticks = [
        tick_values(&chunk.block_ticks, |block| block.name),
        tick_values(&chunk.fluid_ticks, |fluid| fluid.name),
    ];
    marks
        .chain(ticks.map(|ticks| count_and_hash(ticks.into_iter())))
        .collect()
}

/// FNV-1a over the big-endian state ids of a chunk, with x in the inner loop, then z, then y, and
/// over [`marks_and_ticks`].
pub struct ChunkHash(pub u64);

impl ChunkHash {
    pub const fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    pub fn add(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 = (self.0 ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01B3);
        }
    }
}
