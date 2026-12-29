use puffkin_util::{
    math::int_provider::IntProvider,
    random::{RandomGenerator, RandomImpl},
};

use super::{FoliageShape, GrowingTree};
use crate::generation::feature::features::tree::FoliageAttachment;
use crate::generation::proto_chunk::GenerationCache;

#[derive(Debug)]
pub struct SpruceFoliagePlacer {
    pub trunk_height: IntProvider,
}

impl SpruceFoliagePlacer {
    pub fn create_foliage<T: GenerationCache>(
        &self,
        tree: &mut GrowingTree<'_, T>,
        attachment: &FoliageAttachment,
        foliage_height: i32,
        leaf_radius: i32,
        offset: i32,
    ) {
        let mut radius = tree.random.next_bounded_i32(2);
        let mut max_radius = 1;
        let mut min_radius = 0;
        for y in (-foliage_height..=offset).rev() {
            tree.place_leaves_row(self, attachment.pos, radius, y, attachment.double_trunk);
            if radius >= max_radius {
                radius = min_radius;
                min_radius = 1;
                max_radius = (max_radius + 1).min(leaf_radius + attachment.radius_offset);
            } else {
                radius += 1;
            }
        }
    }
}

impl FoliageShape for SpruceFoliagePlacer {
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
