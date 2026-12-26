//! Generates small areas for the comparison with vanilla. The example `world_sweep` uses this too.

use std::collections::HashMap;
use std::error::Error;

use puffkin_blocks::registry::default_registry;
use puffkin_config::lighting::LightingEngineConfig;
use puffkin_core::block::registry::BlockRegistry;
use puffkin_data::dimension::Dimension;
use puffkin_data::{Block, BlockDirection, BlockState, BlockStateId, biome::Biome};
use puffkin_util::math::position::BlockPos;
use puffkin_util::world_seed::Seed;
use puffkin_world::ProtoChunk;
use puffkin_world::chunk_system::{Cache, Chunk, StagedChunkEnum};
use puffkin_world::generation::generator::WorldGenerator;
use puffkin_world::generation::get_world_gen_with_settings;
use puffkin_world::generation::proto_chunk::GenerationCache;
use puffkin_world::world::{BlockAccessor, ShapeUpdateLevel, WorldPortalExt};
use puffkin_world::world_info::FlatLevelGeneratorPreset;

struct Blocks(std::sync::Arc<BlockRegistry>);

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
        _cache: &mut dyn GenerationCache,
        _biome: &'static Biome,
        _chunk_x: i32,
        _chunk_z: i32,
    ) {
    }
}

/// An area of a world, generated in the order that Soulshale's `WorldSweep` uses: the features of every chunk of
/// the area and one ring around it, z in the outer loop.
pub struct GeneratedArea {
    generator: Box<WorldGenerator>,
    blocks: Blocks,
    chunks: HashMap<(i32, i32), Chunk>,
}

impl GeneratedArea {
    pub fn new(kind: &str, seed: i64) -> Result<Self, Box<dyn Error>> {
        let (dimension, settings) = match kind {
            "overworld" | "flat" => (Dimension::OVERWORLD, None),
            "nether" => (Dimension::THE_NETHER, None),
            "end" => (Dimension::THE_END, None),
            "amplified" => (Dimension::OVERWORLD, Some("minecraft:amplified")),
            "large_biomes" => (Dimension::OVERWORLD, Some("minecraft:large_biomes")),
            _ => return Err(format!("unknown kind {kind}").into()),
        };
        let flat = FlatLevelGeneratorPreset::from_name("classic_flat")
            .ok_or("no classic flat preset")?
            .settings;
        let generator = get_world_gen_with_settings(
            Seed(seed as u64),
            dimension,
            kind == "flat",
            flat.to_flat_layers(),
            flat.biome,
            settings,
        );
        Ok(Self {
            generator,
            blocks: Blocks(default_registry()),
            chunks: HashMap::new(),
        })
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
            &self.blocks,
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
            let radius = stage.get_direct_radius();
            for z in z0 - ring..z0 + size + ring {
                for x in x0 - ring..x0 + size + ring {
                    self.advance(x, z, radius, stage);
                }
            }
        }
    }
}

/// FNV-1a over the big-endian state ids of a chunk, with x in the inner loop, then z, then y.
pub struct BlockHash(pub u64);

impl BlockHash {
    pub const fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    pub fn add(&mut self, state: u16) {
        for byte in state.to_be_bytes() {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01B3);
        }
    }
}
