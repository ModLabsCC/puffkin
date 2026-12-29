use puffkin_util::{math::square_f32, random::RandomGenerator};

use super::{FoliageShape, GrowingTree};
use crate::generation::feature::features::tree::FoliageAttachment;
use crate::generation::proto_chunk::GenerationCache;

#[derive(Debug)]
pub struct FancyFoliagePlacer {
    pub height: i32,
}

impl FancyFoliagePlacer {
    pub fn create_foliage<T: GenerationCache>(
        &self,
        tree: &mut GrowingTree<'_, T>,
        attachment: &FoliageAttachment,
        foliage_height: i32,
        leaf_radius: i32,
        offset: i32,
    ) {
        for y in (offset - foliage_height..=offset).rev() {
            let is_outer_row = y == offset || y == offset - foliage_height;
            let radius = leaf_radius + i32::from(!is_outer_row);
            tree.place_leaves_row(self, attachment.pos, radius, y, attachment.double_trunk);
        }
    }
}

impl FoliageShape for FancyFoliagePlacer {
    fn should_skip_location(
        &self,
        _random: &mut RandomGenerator,
        dx: i32,
        _y: i32,
        dz: i32,
        radius: i32,
        _double_trunk: bool,
    ) -> bool {
        square_f32(dx as f32 + 0.5) + square_f32(dz as f32 + 0.5) > (radius * radius) as f32
    }
}
