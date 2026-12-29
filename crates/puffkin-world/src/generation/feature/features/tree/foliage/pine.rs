use puffkin_util::{math::int_provider::IntProvider, random::RandomGenerator};

use super::{FoliageShape, GrowingTree};
use crate::generation::feature::features::tree::FoliageAttachment;
use crate::generation::proto_chunk::GenerationCache;

#[derive(Debug)]
pub struct PineFoliagePlacer {
    pub height: IntProvider,
}

impl PineFoliagePlacer {
    pub fn create_foliage<T: GenerationCache>(
        &self,
        tree: &mut GrowingTree<'_, T>,
        attachment: &FoliageAttachment,
        foliage_height: i32,
        leaf_radius: i32,
        offset: i32,
    ) {
        let mut radius = 0;
        for y in (offset - foliage_height..=offset).rev() {
            tree.place_leaves_row(self, attachment.pos, radius, y, attachment.double_trunk);
            if radius >= 1 && y == offset - foliage_height + 1 {
                radius -= 1;
            } else if radius < leaf_radius + attachment.radius_offset {
                radius += 1;
            }
        }
    }
}

impl FoliageShape for PineFoliagePlacer {
    fn should_skip_location(
        &self,
        _random: &mut RandomGenerator,
        dx: i32,
        _y: i32,
        dz: i32,
        radius: i32,
        _double_trunk: bool,
    ) -> bool {
        dx == radius && dz == radius && radius > 0
    }
}
