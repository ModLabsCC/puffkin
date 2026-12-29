use puffkin_data::{BlockState, Property, block_properties::Axis, tag};
use puffkin_util::{
    math::position::BlockPos,
    random::{RandomGenerator, RandomImpl},
};

use bending::BendingTrunkPlacer;
use cherry::CherryTrunkPlacer;
use dark_oak::DarkOakTrunkPlacer;
use fancy::FancyTrunkPlacer;
use forking::ForkingTrunkPlacer;
use giant::GiantTrunkPlacer;
use mega_jungle::MegaJungleTrunkPlacer;
use poplar::PoplarTrunkPlacer;
use straight::StraightTrunkPlacer;
use upwards_branching::UpwardsBranchingTrunkPlacer;

use super::{FoliageAttachment, GrowingTree, TreeFeature, try_with_property};
use crate::generation::proto_chunk::GenerationCache;

pub mod bending;
pub mod cherry;
pub mod dark_oak;
pub mod fancy;
pub mod forking;
pub mod giant;
pub mod mega_jungle;
pub mod poplar;
pub mod straight;
pub mod upwards_branching;

#[derive(Debug)]
pub struct TrunkPlacer {
    pub base_height: u8,
    pub height_rand_a: u8,
    pub height_rand_b: u8,
    pub r#type: TrunkType,
}

#[derive(Debug)]
pub enum TrunkType {
    Straight(StraightTrunkPlacer),
    Forking(ForkingTrunkPlacer),
    Giant(GiantTrunkPlacer),
    MegaJungle(MegaJungleTrunkPlacer),
    DarkOak(DarkOakTrunkPlacer),
    Fancy(FancyTrunkPlacer),
    Bending(BendingTrunkPlacer),
    UpwardsBranching(UpwardsBranchingTrunkPlacer),
    Cherry(CherryTrunkPlacer),
    Poplar(PoplarTrunkPlacer),
}

impl TrunkPlacer {
    pub fn get_tree_height(&self, random: &mut RandomGenerator) -> i32 {
        i32::from(self.base_height)
            + random.next_bounded_i32(i32::from(self.height_rand_a) + 1)
            + random.next_bounded_i32(i32::from(self.height_rand_b) + 1)
    }

    pub fn place_trunk<T: GenerationCache>(
        &self,
        tree: &mut GrowingTree<'_, T>,
        height: i32,
        origin: BlockPos,
    ) -> Vec<FoliageAttachment> {
        match &self.r#type {
            TrunkType::Straight(placer) => placer.place_trunk(tree, height, origin),
            TrunkType::Forking(_) => ForkingTrunkPlacer::place_trunk(tree, height, origin),
            TrunkType::Giant(_) => GiantTrunkPlacer::place_trunk(tree, height, origin),
            TrunkType::MegaJungle(_) => MegaJungleTrunkPlacer::place_trunk(tree, height, origin),
            TrunkType::DarkOak(_) => DarkOakTrunkPlacer::place_trunk(tree, height, origin),
            TrunkType::Fancy(_) => FancyTrunkPlacer::place_trunk(tree, height, origin),
            TrunkType::Bending(placer) => placer.place_trunk(tree, height, origin),
            TrunkType::UpwardsBranching(placer) => placer.place_trunk(tree, height, origin),
            TrunkType::Cherry(placer) => placer.place_trunk(tree, height, origin),
            TrunkType::Poplar(placer) => placer.place_trunk(tree, height, origin),
        }
    }

    fn valid_tree_pos<T: GenerationCache>(&self, level: &T, pos: BlockPos) -> bool {
        TreeFeature::valid_tree_pos(level, pos)
            || matches!(&self.r#type, TrunkType::UpwardsBranching(placer)
            if placer.can_grow_through.contains(
                GenerationCache::get_block_state(level, &pos.0).to_block_id().as_u16()
            ))
    }

    pub fn is_free<T: GenerationCache>(&self, level: &T, pos: BlockPos) -> bool {
        self.valid_tree_pos(level, pos)
            || GenerationCache::get_block_state(level, &pos.0)
                .to_block_id()
                .has_tag(tag::Block::MINECRAFT_LOGS)
    }
}

/// The parts that vanilla's trunk placers share.
impl<T: GenerationCache> GrowingTree<'_, T> {
    fn place_below_trunk_block(&mut self, pos: BlockPos) {
        let provider = &self.feature.below_trunk_provider;
        if let Some(state) =
            provider.get_optional(self.block_registry, self.level, self.random, pos)
        {
            self.set_trunk(pos, state);
        }
    }

    fn place_log(&mut self, pos: BlockPos) -> bool {
        self.place_log_with(pos, |state| state)
    }

    fn place_log_along(&mut self, pos: BlockPos, axis: Axis) -> bool {
        self.place_log_with(pos, |state| try_with_property(state, Property::Axis(axis)))
    }

    fn place_log_with(
        &mut self,
        pos: BlockPos,
        modify: impl FnOnce(&'static BlockState) -> &'static BlockState,
    ) -> bool {
        if !self.feature.trunk_placer.valid_tree_pos(self.level, pos) {
            return false;
        }
        let state = self.state(&self.feature.trunk_provider, pos);
        self.set_trunk(pos, modify(state));
        true
    }

    fn place_log_if_free(&mut self, pos: BlockPos) {
        if self.feature.trunk_placer.is_free(self.level, pos) {
            self.place_log(pos);
        }
    }
}
