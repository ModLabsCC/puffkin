use puffkin_data::BlockDirection;
use puffkin_util::{math::position::BlockPos, random::RandomImpl};

use super::{FoliageAttachment, GrowingTree};
use crate::generation::proto_chunk::GenerationCache;

#[derive(Debug)]
pub struct ForkingTrunkPlacer;

impl ForkingTrunkPlacer {
    pub fn place_trunk<T: GenerationCache>(
        tree: &mut GrowingTree<'_, T>,
        height: i32,
        origin: BlockPos,
    ) -> Vec<FoliageAttachment> {
        tree.place_below_trunk_block(origin.down());

        let mut attachments = Vec::new();
        let lean_direction = BlockDirection::random_horizontal(tree.random);
        let lean_height = height - tree.random.next_bounded_i32(4) - 1;
        let mut lean_steps = 3 - tree.random.next_bounded_i32(3);
        let mut column = origin;
        let mut top = None;
        for y in 0..height {
            if y >= lean_height && lean_steps > 0 {
                column = column.offset(lean_direction.to_offset());
                lean_steps -= 1;
            }
            if tree.place_log(column.up_height(y)) {
                top = Some(y + 1);
            }
        }
        if let Some(y) = top {
            attachments.push(FoliageAttachment::new(column.up_height(y), 1, false));
        }

        let branch_direction = BlockDirection::random_horizontal(tree.random);
        if branch_direction != lean_direction {
            let branch_pos = lean_height - tree.random.next_bounded_i32(2) - 1;
            let branch_steps = 1 + tree.random.next_bounded_i32(3);
            column = origin;
            top = None;
            for y in branch_pos..height.min(branch_pos + branch_steps) {
                if y >= 1 {
                    column = column.offset(branch_direction.to_offset());
                    if tree.place_log(column.up_height(y)) {
                        top = Some(y + 1);
                    }
                }
            }
            if let Some(y) = top {
                attachments.push(FoliageAttachment::new(column.up_height(y), 0, false));
            }
        }
        attachments
    }
}
