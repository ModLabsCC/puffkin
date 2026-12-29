use puffkin_util::{
    math::{cos, position::BlockPos, sin},
    random::RandomImpl,
};

use super::{FoliageAttachment, GrowingTree, giant::GiantTrunkPlacer};
use crate::generation::proto_chunk::GenerationCache;

#[derive(Debug)]
pub struct MegaJungleTrunkPlacer;

impl MegaJungleTrunkPlacer {
    pub fn place_trunk<T: GenerationCache>(
        tree: &mut GrowingTree<'_, T>,
        height: i32,
        origin: BlockPos,
    ) -> Vec<FoliageAttachment> {
        let mut attachments = GiantTrunkPlacer::place_trunk(tree, height, origin);

        let mut branch_height = height - 2 - tree.random.next_bounded_i32(4);
        while branch_height > height / 2 {
            let angle = tree.random.next_f32() * (std::f64::consts::PI * 2.0) as f32;
            let mut end = origin.up_height(branch_height);
            for step in 0..5 {
                let x = (1.5f32 + cos(angle) * step as f32) as i32;
                let z = (1.5f32 + sin(angle) * step as f32) as i32;
                tree.place_log(origin.add(x, branch_height - 3 + step / 2, z));
                end = origin.add(x, branch_height, z);
            }
            attachments.push(FoliageAttachment::new(end, -2, false));
            branch_height -= 2 + tree.random.next_bounded_i32(4);
        }
        attachments
    }
}
