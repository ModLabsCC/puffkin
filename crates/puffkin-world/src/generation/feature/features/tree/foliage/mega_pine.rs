use puffkin_util::{
    math::{int_provider::IntProvider, position::BlockPos},
    random::RandomGenerator,
};

use super::{FoliageShape, GrowingTree, is_outside_round_row};
use crate::generation::feature::features::tree::FoliageAttachment;
use crate::generation::proto_chunk::GenerationCache;

#[derive(Debug)]
pub struct MegaPineFoliagePlacer {
    pub crown_height: IntProvider,
}

impl MegaPineFoliagePlacer {
    pub fn create_foliage<T: GenerationCache>(
        &self,
        tree: &mut GrowingTree<'_, T>,
        attachment: &FoliageAttachment,
        foliage_height: i32,
        leaf_radius: i32,
        offset: i32,
    ) {
        let origin = attachment.pos.0;
        let mut previous_radius = 0;
        for y in origin.y - foliage_height + offset..=origin.y + offset {
            let below = origin.y - y;
            let smooth_radius = leaf_radius
                + attachment.radius_offset
                + (below as f32 / foliage_height as f32 * 3.5).floor() as i32;
            let is_jagged = below > 0 && smooth_radius == previous_radius && y & 1 == 0;
            tree.place_leaves_row(
                self,
                BlockPos::new(origin.x, y, origin.z),
                smooth_radius + i32::from(is_jagged),
                0,
                attachment.double_trunk,
            );
            previous_radius = smooth_radius;
        }
    }
}

impl FoliageShape for MegaPineFoliagePlacer {
    fn should_skip_location(
        &self,
        _random: &mut RandomGenerator,
        dx: i32,
        _y: i32,
        dz: i32,
        radius: i32,
        _double_trunk: bool,
    ) -> bool {
        is_outside_round_row(dx, dz, radius)
    }
}
