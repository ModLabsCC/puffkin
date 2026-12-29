use puffkin_util::random::RandomGenerator;

use super::{FoliageShape, GrowingTree};
use crate::generation::feature::features::tree::FoliageAttachment;
use crate::generation::proto_chunk::GenerationCache;

#[derive(Debug)]
pub struct AcaciaFoliagePlacer;

impl AcaciaFoliagePlacer {
    pub fn create_foliage<T: GenerationCache>(
        &self,
        tree: &mut GrowingTree<'_, T>,
        attachment: &FoliageAttachment,
        foliage_height: i32,
        leaf_radius: i32,
        offset: i32,
    ) {
        let double_trunk = attachment.double_trunk;
        let pos = attachment.pos.up_height(offset);
        let radius = leaf_radius + attachment.radius_offset;
        tree.place_leaves_row(self, pos, radius, -1 - foliage_height, double_trunk);
        tree.place_leaves_row(self, pos, leaf_radius - 1, -foliage_height, double_trunk);
        tree.place_leaves_row(self, pos, radius - 1, 0, double_trunk);
    }
}

impl FoliageShape for AcaciaFoliagePlacer {
    fn should_skip_location(
        &self,
        _random: &mut RandomGenerator,
        dx: i32,
        y: i32,
        dz: i32,
        radius: i32,
        _double_trunk: bool,
    ) -> bool {
        if y == 0 {
            (dx > 1 || dz > 1) && dx != 0 && dz != 0
        } else {
            dx == radius && dz == radius && radius > 0
        }
    }
}
