use puffkin_data::BlockDirection;
use puffkin_util::{math::position::BlockPos, random::RandomImpl};

use super::{FoliageAttachment, GrowingTree};
use crate::generation::feature::features::tree::TreeFeature;
use crate::generation::proto_chunk::GenerationCache;

#[derive(Debug)]
pub struct DarkOakTrunkPlacer;

impl DarkOakTrunkPlacer {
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

        let lean_direction = BlockDirection::random_horizontal(tree.random).to_offset();
        let lean_height = height - tree.random.next_bounded_i32(4);
        let mut lean_steps = 2 - tree.random.next_bounded_i32(3);
        let mut column = origin;
        let top = origin.0.y + height - 1;
        for dy in 0..height {
            if dy >= lean_height && lean_steps > 0 {
                column = column.offset(lean_direction);
                lean_steps -= 1;
            }

            let pos = column.up_height(dy);
            let state = GenerationCache::get_block_state(tree.level, &pos.0);
            if TreeFeature::is_air_or_leaves(state.to_state(), state.to_block_id()) {
                tree.place_log(pos);
                tree.place_log(pos.east());
                tree.place_log(pos.south());
                tree.place_log(pos.east().south());
            }
        }

        let mut attachments = vec![FoliageAttachment::new(
            BlockPos::new(column.0.x, top, column.0.z),
            0,
            true,
        )];
        for ox in -1..=2 {
            for oz in -1..=2 {
                if (0..=1).contains(&ox) && (0..=1).contains(&oz)
                    || tree.random.next_bounded_i32(3) > 0
                {
                    continue;
                }
                let end = BlockPos::new(origin.0.x + ox, top, origin.0.z + oz);
                for branch_y in 0..tree.random.next_bounded_i32(3) + 2 {
                    tree.place_log(end.down_height(branch_y + 1));
                }
                attachments.push(FoliageAttachment::new(end, 0, false));
            }
        }
        attachments
    }
}
