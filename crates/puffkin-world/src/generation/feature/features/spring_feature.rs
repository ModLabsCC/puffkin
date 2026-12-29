use puffkin_data::{
    BlockDirection, BlockState, BlockStateId, fluid::Fluid, loaded_tags::HolderSet,
};
use puffkin_util::{math::position::BlockPos, random::RandomGenerator};

use crate::generation::proto_chunk::GenerationCache;
use crate::world::WorldPortalExt;

#[derive(Debug)]
pub struct SpringFeatureFeature {
    pub state: &'static BlockState,
    pub requires_block_below: bool,
    pub rock_count: i32,
    pub hole_count: i32,
    pub valid_blocks: HolderSet,
}

impl SpringFeatureFeature {
    pub fn generate<T: GenerationCache>(
        &self,
        _block_registry: &dyn WorldPortalExt,
        chunk: &mut T,
        _random: &mut RandomGenerator,
        pos: BlockPos,
    ) -> bool {
        let is_valid =
            |state: BlockStateId| self.valid_blocks.contains(state.to_block_id().as_u16());

        if !is_valid(GenerationCache::get_block_state(chunk, &pos.up().0)) {
            return false;
        }
        if self.requires_block_below
            && !is_valid(GenerationCache::get_block_state(chunk, &pos.down().0))
        {
            return false;
        }
        let state = GenerationCache::get_block_state(chunk, &pos.0);
        if !state.to_state().is_air() && !is_valid(state) {
            return false;
        }

        let sides = [
            BlockDirection::West,
            BlockDirection::East,
            BlockDirection::North,
            BlockDirection::South,
            BlockDirection::Down,
        ];
        let valid = sides
            .iter()
            .filter(|side| {
                let side = pos.offset(side.to_offset());
                is_valid(GenerationCache::get_block_state(chunk, &side.0))
            })
            .count() as i32;
        let air = sides
            .iter()
            .filter(|side| chunk.is_air(&pos.offset(side.to_offset()).0))
            .count() as i32;
        if valid == self.rock_count && air == self.hole_count {
            chunk.set_block_state(&pos.0, self.state);
            Self::schedule_first_tick(chunk, pos, self.state);
            return true;
        }
        false
    }

    /// Like vanilla's `SpringFeature`, a placed spring ticks once so it starts flowing.
    fn schedule_first_tick<T: GenerationCache>(chunk: &mut T, pos: BlockPos, state: &BlockState) {
        let fluid = Fluid::of_block_state(state.id);
        if fluid.id != Fluid::EMPTY.id
            && let Some(target) = chunk.get_chunk_mut(pos.0.x >> 4, pos.0.z >> 4)
        {
            target.schedule_fluid_tick(pos.0.x, pos.0.y, pos.0.z, fluid);
        }
    }
}
