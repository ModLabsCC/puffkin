use puffkin_data::BlockDirection;
use puffkin_util::{
    math::{int_provider::IntProvider, position::BlockPos},
    random::RandomImpl,
};

use super::{FoliageAttachment, GrowingTree};
use crate::generation::proto_chunk::GenerationCache;

#[derive(Debug)]
pub struct BendingTrunkPlacer {
    pub min_height_for_leaves: u32,
    pub bend_length: IntProvider,
}

impl BendingTrunkPlacer {
    pub fn place_trunk<T: GenerationCache>(
        &self,
        tree: &mut GrowingTree<'_, T>,
        height: i32,
        origin: BlockPos,
    ) -> Vec<FoliageAttachment> {
        let direction = BlockDirection::random_horizontal(tree.random).to_offset();
        let log_height = height - 1;
        let mut pos = origin;
        tree.place_below_trunk_block(pos.down());

        let mut attachments = Vec::new();
        for i in 0..=log_height {
            if i + 1 >= log_height + tree.random.next_bounded_i32(2) {
                pos = pos.offset(direction);
            }
            tree.place_log(pos);
            if i >= self.min_height_for_leaves as i32 {
                attachments.push(FoliageAttachment::new(pos, 0, false));
            }
            pos = pos.up();
        }

        for _ in 0..=self.bend_length.get(tree.random) {
            tree.place_log(pos);
            attachments.push(FoliageAttachment::new(pos, 0, false));
            pos = pos.offset(direction);
        }
        attachments
    }
}
