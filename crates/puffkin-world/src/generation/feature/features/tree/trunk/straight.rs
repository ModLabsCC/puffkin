use puffkin_util::math::{int_provider::IntProvider, position::BlockPos};

use super::{FoliageAttachment, GrowingTree};
use crate::generation::proto_chunk::GenerationCache;

#[derive(Debug)]
pub struct StraightTrunkPlacer {
    pub trunk_width: IntProvider,
}

impl StraightTrunkPlacer {
    pub fn place_trunk<T: GenerationCache>(
        &self,
        tree: &mut GrowingTree<'_, T>,
        height: i32,
        origin: BlockPos,
    ) -> Vec<FoliageAttachment> {
        let trunk_width = self.trunk_width.get(tree.random);
        let to_north_west = (trunk_width - 1) / 2;
        let to_south_east = trunk_width / 2;
        let north_west = origin.add(-to_north_west, 0, -to_north_west);
        let south_east = origin.add(to_south_east, 0, to_south_east);

        for pos in BlockPos::between_closed(north_west, south_east) {
            tree.place_below_trunk_block(pos.down());
        }
        for y in 0..height {
            for pos in BlockPos::between_closed(north_west, south_east) {
                tree.place_log(pos.up_height(y));
            }
        }
        vec![FoliageAttachment::new(
            north_west.up_height(height),
            0,
            trunk_width == 2,
        )]
    }
}
