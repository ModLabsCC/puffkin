use puffkin_data::BlockDirection;
use puffkin_util::math::int_provider::{IntProvider, UniformIntProvider};
use puffkin_util::math::position::BlockPos;
use puffkin_util::random::RandomImpl;

use super::{FoliageAttachment, GrowingTree};
use crate::generation::proto_chunk::GenerationCache;

#[derive(Debug)]
pub struct CherryTrunkPlacer {
    pub count: IntProvider,
    pub horizontal_length: IntProvider,
    pub start_offset_from_top: UniformIntProvider,
    pub end_offset_from_top: IntProvider,
}

impl CherryTrunkPlacer {
    pub fn place_trunk<T: GenerationCache>(
        &self,
        tree: &mut GrowingTree<'_, T>,
        height: i32,
        origin: BlockPos,
    ) -> Vec<FoliageAttachment> {
        tree.place_below_trunk_block(origin.down());

        let first_branch = (height - 1 + self.start_offset_from_top.get(tree.random)).max(0);
        let second_start_offset = UniformIntProvider::new(
            self.start_offset_from_top.min_inclusive,
            self.start_offset_from_top.max_inclusive - 1,
        );
        let mut second_branch = (height - 1 + second_start_offset.get(tree.random)).max(0);
        if second_branch >= first_branch {
            second_branch += 1;
        }

        let branch_count = self.count.get(tree.random);
        let has_middle_branch = branch_count == 3;
        let has_both_side_branches = branch_count >= 2;
        let trunk_height = if has_middle_branch {
            height
        } else if has_both_side_branches {
            first_branch.max(second_branch) + 1
        } else {
            first_branch + 1
        };

        for y in 0..trunk_height {
            tree.place_log(origin.up_height(y));
        }

        let mut attachments = Vec::new();
        if has_middle_branch {
            attachments.push(FoliageAttachment::new(
                origin.up_height(trunk_height),
                0,
                false,
            ));
        }

        let direction =
            BlockDirection::from_cardinal_direction(BlockDirection::random_horizontal(tree.random));
        attachments.push(self.generate_branch(
            tree,
            height,
            origin,
            direction,
            first_branch,
            first_branch < trunk_height - 1,
        ));
        if has_both_side_branches {
            attachments.push(self.generate_branch(
                tree,
                height,
                origin,
                direction.opposite(),
                second_branch,
                second_branch < trunk_height - 1,
            ));
        }
        attachments
    }

    fn generate_branch<T: GenerationCache>(
        &self,
        tree: &mut GrowingTree<'_, T>,
        height: i32,
        origin: BlockPos,
        direction: BlockDirection,
        offset_from_origin: i32,
        middle_continues_upwards: bool,
    ) -> FoliageAttachment {
        let mut pos = origin.up_height(offset_from_origin);
        let end_offset = height - 1 + self.end_offset_from_top.get(tree.random);
        let extend_away_from_trunk = middle_continues_upwards || end_offset < offset_from_origin;
        let distance_to_trunk =
            self.horizontal_length.get(tree.random) + i32::from(extend_away_from_trunk);
        let end = origin
            .offset(direction.to_offset() * distance_to_trunk)
            .up_height(end_offset);

        for _ in 0..if extend_away_from_trunk { 2 } else { 1 } {
            pos = pos.offset(direction.to_offset());
            tree.place_log_along(pos, direction.to_axis());
        }

        let vertical = if end.0.y > pos.0.y { 1 } else { -1 };
        loop {
            let distance = pos.manhattan_distance(end);
            if distance == 0 {
                return FoliageAttachment::new(end.up(), 0, false);
            }

            let chance_to_grow_vertically = (end.0.y - pos.0.y).abs() as f32 / distance as f32;
            if tree.random.next_f32() < chance_to_grow_vertically {
                pos = pos.up_height(vertical);
                tree.place_log(pos);
            } else {
                pos = pos.offset(direction.to_offset());
                tree.place_log_along(pos, direction.to_axis());
            }
        }
    }
}
