use puffkin_data::fluid::{Fluid, FluidState};
use puffkin_data::loaded_tags::HolderSet;
use puffkin_data::{BlockDirection, BlockState, BlockStateId};
use puffkin_util::HeightMap;
use puffkin_util::math::{position::BlockPos, vector3::Vector3};
use puffkin_util::y_offset::YOffset;

use crate::generation::proto_chunk::GenerationCache;
use crate::{block::BlockStateCodec, world::WorldPortalExt};

#[derive(Debug)]
pub enum BlockPredicate {
    MatchingBlocks(MatchingBlocksBlockPredicate),
    MatchingBlockTag(MatchingBlockTagPredicate),
    MatchingFluids(MatchingFluidsBlockPredicate),
    MatchingBiomes(MatchingBiomesBlockPredicate),
    HasSturdyFace(HasSturdyFacePredicate),
    Solid(SolidBlockPredicate),
    Replaceable(ReplaceableBlockPredicate),
    WouldSurvive(WouldSurviveBlockPredicate),
    InsideWorldBounds(InsideWorldBoundsBlockPredicate),
    HeightRange(HeightRangeBlockPredicate),
    BelowHeightmap(BelowHeightmapBlockPredicate),
    AnyOf(AnyOfBlockPredicate),
    AllOf(AllOfBlockPredicate),
    Not(NotBlockPredicate),
    VolumeMatch(VolumeMatchBlockPredicate),
    Unobstructed(UnobstructedBlockPredicate),
    AlwaysTrue,
}

impl BlockPredicate {
    pub fn test<T: GenerationCache>(
        &self,
        block_registry: &dyn WorldPortalExt,
        chunk: &T,
        pos: &BlockPos,
    ) -> bool {
        match self {
            Self::MatchingBlocks(predicate) => predicate.test(chunk, pos),
            Self::MatchingBlockTag(predicate) => predicate.test(chunk, pos),
            Self::MatchingFluids(predicate) => predicate.test(chunk, pos),
            Self::MatchingBiomes(predicate) => predicate.test(chunk, pos),
            Self::HasSturdyFace(predicate) => predicate.test(chunk, pos),
            Self::Solid(predicate) => predicate.test(chunk, pos),
            Self::Replaceable(predicate) => predicate.test(chunk, pos),
            Self::WouldSurvive(predicate) => predicate.test(block_registry, chunk, pos),
            Self::InsideWorldBounds(predicate) => predicate.test(chunk, pos),
            Self::HeightRange(predicate) => predicate.test(chunk, pos),
            Self::BelowHeightmap(predicate) => predicate.test(chunk, pos),
            Self::AnyOf(predicate) => predicate.test(block_registry, chunk, pos),
            Self::AllOf(predicate) => predicate.test(block_registry, chunk, pos),
            Self::Not(predicate) => predicate.test(block_registry, chunk, pos),
            Self::VolumeMatch(predicate) => predicate.test(block_registry, chunk, pos),
            Self::Unobstructed(predicate) => predicate.test(chunk, pos),
            Self::AlwaysTrue => true,
        }
    }
}

#[derive(Debug)]
pub struct MatchingBlocksBlockPredicate {
    pub offset: OffsetBlocksBlockPredicate,
    pub blocks: HolderSet,
}

impl MatchingBlocksBlockPredicate {
    pub fn test<T: GenerationCache>(&self, chunk: &T, pos: &BlockPos) -> bool {
        let state = self.offset.get_id(chunk, pos);
        self.blocks.contains(state.to_block_id().as_u16())
    }
}

#[derive(Debug)]
pub struct InsideWorldBoundsBlockPredicate {
    pub offset: Vector3<i32>,
}

impl InsideWorldBoundsBlockPredicate {
    pub fn test<T: GenerationCache>(&self, chunk: &T, pos: &BlockPos) -> bool {
        let pos = pos.offset(self.offset);
        !chunk.out_of_height(pos.0.y as i16)
    }
}

#[derive(Debug)]
pub struct HeightRangeBlockPredicate {
    pub min_inclusive: YOffset,
    pub max_inclusive: YOffset,
}

impl HeightRangeBlockPredicate {
    pub fn test<T: GenerationCache>(&self, chunk: &T, pos: &BlockPos) -> bool {
        let min =
            self.min_inclusive
                .resolve_y(chunk.bottom_y(), chunk.height(), chunk.get_sea_level());
        let max =
            self.max_inclusive
                .resolve_y(chunk.bottom_y(), chunk.height(), chunk.get_sea_level());
        pos.0.y >= min && pos.0.y <= max
    }
}

#[derive(Debug)]
pub struct BelowHeightmapBlockPredicate {
    pub heightmap: HeightMap,
}

impl BelowHeightmapBlockPredicate {
    pub fn test<T: GenerationCache>(&self, chunk: &T, pos: &BlockPos) -> bool {
        pos.0.y < chunk.get_top_y(&self.heightmap, pos.0.x, pos.0.z)
    }
}

#[derive(Debug)]
pub struct MatchingFluidsBlockPredicate {
    pub offset: OffsetBlocksBlockPredicate,
    pub fluids: HolderSet,
    /// What the property `source` of the fluid has to be.
    pub source: Option<bool>,
}

impl MatchingFluidsBlockPredicate {
    pub fn test<T: GenerationCache>(&self, chunk: &T, pos: &BlockPos) -> bool {
        let (fluid, state) = self.offset.get_fluid_and_fluid_state(chunk, pos);
        self.fluids.contains(fluid.id) && self.source.is_none_or(|source| source == state.is_source)
    }
}

#[derive(Debug)]
pub struct MatchingBiomesBlockPredicate {
    pub biomes: HolderSet,
}

impl MatchingBiomesBlockPredicate {
    pub fn test<T: GenerationCache>(&self, chunk: &T, pos: &BlockPos) -> bool {
        let biome = chunk.get_biome_for_terrain_gen(pos.0.x, pos.0.y, pos.0.z);
        self.biomes.contains(u16::from(biome.id))
    }
}

#[derive(Debug)]
pub struct MatchingBlockTagPredicate {
    pub offset: OffsetBlocksBlockPredicate,
    pub tag: HolderSet,
}

impl MatchingBlockTagPredicate {
    pub fn test<T: GenerationCache>(&self, chunk: &T, pos: &BlockPos) -> bool {
        let state = self.offset.get_id(chunk, pos);
        self.tag.contains(state.to_block_id().as_u16())
    }
}

#[derive(Debug)]
pub struct HasSturdyFacePredicate {
    pub offset: OffsetBlocksBlockPredicate,
    pub direction: BlockDirection,
}

impl HasSturdyFacePredicate {
    pub fn test<T: GenerationCache>(&self, chunk: &T, pos: &BlockPos) -> bool {
        let state = self.offset.get_state(chunk, pos);
        state.is_side_solid(self.direction)
    }
}

#[derive(Debug)]
pub struct AnyOfBlockPredicate {
    pub predicates: Vec<BlockPredicate>,
}

impl AnyOfBlockPredicate {
    pub fn test<T: GenerationCache>(
        &self,
        block_registry: &dyn WorldPortalExt,
        chunk: &T,
        pos: &BlockPos,
    ) -> bool {
        for predicate in &self.predicates {
            if !predicate.test(block_registry, chunk, pos) {
                continue;
            }
            return true;
        }
        false
    }
}

#[derive(Debug)]
pub struct AllOfBlockPredicate {
    pub predicates: Vec<BlockPredicate>,
}

impl AllOfBlockPredicate {
    pub fn test<T: GenerationCache>(
        &self,
        block_registry: &dyn WorldPortalExt,
        chunk: &T,
        pos: &BlockPos,
    ) -> bool {
        for predicate in &self.predicates {
            if predicate.test(block_registry, chunk, pos) {
                continue;
            }
            return false;
        }
        true
    }
}

/// Matches if every block between two offsets does.
#[derive(Debug)]
pub struct VolumeMatchBlockPredicate {
    pub min: Vector3<i32>,
    pub max: Vector3<i32>,
    pub predicate: Box<BlockPredicate>,
}

impl VolumeMatchBlockPredicate {
    pub fn test<T: GenerationCache>(
        &self,
        block_registry: &dyn WorldPortalExt,
        chunk: &T,
        pos: &BlockPos,
    ) -> bool {
        BlockPos::iterate(pos.offset(self.min), pos.offset(self.max))
            .all(|pos| self.predicate.test(block_registry, chunk, &pos))
    }
}

#[derive(Debug)]
pub struct NotBlockPredicate {
    pub predicate: Box<BlockPredicate>,
}

impl NotBlockPredicate {
    pub fn test<T: GenerationCache>(
        &self,
        block_registry: &dyn WorldPortalExt,
        chunk: &T,
        pos: &BlockPos,
    ) -> bool {
        !self.predicate.test(block_registry, chunk, pos)
    }
}

#[derive(Debug)]
pub struct SolidBlockPredicate {
    pub offset: OffsetBlocksBlockPredicate,
}

impl SolidBlockPredicate {
    pub fn test<T: GenerationCache>(&self, chunk: &T, pos: &BlockPos) -> bool {
        let state = self.offset.get_state(chunk, pos);
        state.is_solid()
    }
}

#[derive(Debug)]
pub struct WouldSurviveBlockPredicate {
    pub offset: OffsetBlocksBlockPredicate,
    pub state: BlockStateCodec,
}

impl WouldSurviveBlockPredicate {
    pub fn test<T: GenerationCache>(
        &self,
        block_registry: &dyn WorldPortalExt,
        chunk: &T,
        pos: &BlockPos,
    ) -> bool {
        let block = self.state.get_block();
        let state = self.state.get_state();

        let pos = self.offset.get(pos);
        block_registry.can_place_at(block, state, chunk, &pos)
    }
}

#[derive(Debug)]
pub struct ReplaceableBlockPredicate {
    pub offset: OffsetBlocksBlockPredicate,
}

impl ReplaceableBlockPredicate {
    pub fn test<T: GenerationCache>(&self, chunk: &T, pos: &BlockPos) -> bool {
        let state = self.offset.get_state(chunk, pos);
        state.replaceable()
    }
}

#[derive(Debug)]
pub struct UnobstructedBlockPredicate {
    pub offset: Option<Vector3<i32>>,
}

impl UnobstructedBlockPredicate {
    pub const fn test<T: GenerationCache>(&self, _chunk: &T, _pos: &BlockPos) -> bool {
        true
    }
}

#[derive(Debug)]
pub struct OffsetBlocksBlockPredicate {
    pub offset: Option<Vector3<i32>>,
}

impl OffsetBlocksBlockPredicate {
    #[must_use]
    pub fn get(&self, pos: &BlockPos) -> BlockPos {
        if let Some(offset) = self.offset {
            return pos.offset(offset);
        }
        *pos
    }
    pub fn get_id<T: GenerationCache>(&self, chunk: &T, pos: &BlockPos) -> BlockStateId {
        let pos = self.get(pos);
        GenerationCache::get_block_state(chunk, &pos.0)
    }

    pub fn get_fluid_and_fluid_state<T: GenerationCache>(
        &self,
        chunk: &T,
        pos: &BlockPos,
    ) -> (&'static Fluid, FluidState) {
        let pos = self.get(pos);
        GenerationCache::get_fluid_and_fluid_state(chunk, &pos.0)
    }

    pub fn get_state<T: GenerationCache>(&self, chunk: &T, pos: &BlockPos) -> &'static BlockState {
        let pos = self.get(pos);
        GenerationCache::get_block_state(chunk, &pos.0).to_state()
    }
}
