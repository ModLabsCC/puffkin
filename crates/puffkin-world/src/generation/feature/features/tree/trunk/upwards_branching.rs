use puffkin_data::BlockDirection;
use puffkin_data::block_properties::HorizontalFacing;
use puffkin_data::loaded_tags::HolderSet;
use puffkin_util::math::int_provider::IntProvider;
use puffkin_util::math::position::BlockPos;
use puffkin_util::random::RandomImpl;

use super::{FoliageAttachment, GrowingTree};
use crate::generation::proto_chunk::GenerationCache;

#[derive(Debug)]
pub struct UpwardsBranchingTrunkPlacer {
    pub extra_branch_steps: IntProvider,
    pub place_branch_per_log_probability: f32,
    pub extra_branch_length: IntProvider,
    pub can_grow_through: HolderSet,
}

impl UpwardsBranchingTrunkPlacer {
    pub fn place_trunk<T: GenerationCache>(
        &self,
        tree: &mut GrowingTree<'_, T>,
        height: i32,
        origin: BlockPos,
    ) -> Vec<FoliageAttachment> {
        let mut attachments = Vec::new();
        for y in 0..height {
            let pos = origin.up_height(y);
            if tree.place_log(pos)
                && y < height - 1
                && tree.random.next_f32() < self.place_branch_per_log_probability
            {
                let direction = BlockDirection::random_horizontal(tree.random);
                let length = self.extra_branch_length.get(tree.random);
                let start = (length - self.extra_branch_length.get(tree.random) - 1).max(0);
                let steps = self.extra_branch_steps.get(tree.random);
                Self::place_branch(tree, height, &mut attachments, pos, direction, start, steps);
            }
            if y == height - 1 {
                attachments.push(FoliageAttachment::new(pos.up(), 0, false));
            }
        }
        attachments
    }

    fn place_branch<T: GenerationCache>(
        tree: &mut GrowingTree<'_, T>,
        height: i32,
        attachments: &mut Vec<FoliageAttachment>,
        origin: BlockPos,
        direction: HorizontalFacing,
        start: i32,
        steps: i32,
    ) {
        let mut column = origin;
        let mut height_along_branch = start;
        for y in start..height.min(start + steps) {
            if y >= 1 {
                column = column.offset(direction.to_offset());
                height_along_branch = y;
                if tree.place_log(column.up_height(y)) {
                    height_along_branch += 1;
                }
                attachments.push(FoliageAttachment::new(column.up_height(y), 0, false));
            }
        }

        if height_along_branch > 1 {
            let end = column.up_height(height_along_branch);
            attachments.push(FoliageAttachment::new(end, 0, false));
            attachments.push(FoliageAttachment::new(end.down_height(2), 0, false));
        }
    }
}
