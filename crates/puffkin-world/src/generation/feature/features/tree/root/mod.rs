use mangrove::MangroveRootPlacer;
use puffkin_util::{math::position::BlockPos, random::RandomGenerator};

use super::GrowingTree;
use crate::generation::proto_chunk::GenerationCache;

pub mod mangrove;

#[derive(Debug)]
pub enum RootPlacer {
    Mangrove(MangroveRootPlacer),
}

impl RootPlacer {
    pub fn trunk_origin(&self, origin: BlockPos, random: &mut RandomGenerator) -> BlockPos {
        match self {
            Self::Mangrove(placer) => origin.up_height(placer.trunk_offset_y.get(random)),
        }
    }

    pub fn place_roots<T: GenerationCache>(
        &self,
        tree: &mut GrowingTree<'_, T>,
        origin: BlockPos,
        trunk_origin: BlockPos,
    ) -> bool {
        match self {
            Self::Mangrove(placer) => placer.place_roots(tree, origin, trunk_origin),
        }
    }
}
