use puffkin_util::math::position::BlockPos;

use super::{FoliageAttachment, GrowingTree};
use crate::generation::proto_chunk::GenerationCache;

pub struct StraightTrunkPlacer;

impl StraightTrunkPlacer {
    pub fn place_trunk<T: GenerationCache>(
        tree: &mut GrowingTree<'_, T>,
        height: i32,
        origin: BlockPos,
    ) -> Vec<FoliageAttachment> {
        tree.place_below_trunk_block(origin.down());
        for y in 0..height {
            tree.place_log(origin.up_height(y));
        }
        vec![FoliageAttachment::new(origin.up_height(height), 0, false)]
    }
}
