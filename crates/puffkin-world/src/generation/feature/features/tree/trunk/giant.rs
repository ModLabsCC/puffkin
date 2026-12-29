use puffkin_util::math::position::BlockPos;

use super::{FoliageAttachment, GrowingTree};
use crate::generation::proto_chunk::GenerationCache;

#[derive(Debug)]
pub struct GiantTrunkPlacer;

impl GiantTrunkPlacer {
    pub fn place_trunk<T: GenerationCache>(
        tree: &mut GrowingTree<'_, T>,
        height: i32,
        origin: BlockPos,
    ) -> Vec<FoliageAttachment> {
        let below = origin.down();
        tree.place_below_trunk_block(below);
        tree.place_below_trunk_block(below.east());
        tree.place_below_trunk_block(below.south());
        tree.place_below_trunk_block(below.south().east());

        for y in 0..height {
            let pos = origin.up_height(y);
            tree.place_log_if_free(pos);
            if y < height - 1 {
                tree.place_log_if_free(pos.east());
                tree.place_log_if_free(pos.east().south());
                tree.place_log_if_free(pos.south());
            }
        }
        vec![FoliageAttachment::new(origin.up_height(height), 0, true)]
    }
}
