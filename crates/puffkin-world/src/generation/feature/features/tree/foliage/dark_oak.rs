use puffkin_util::random::{RandomGenerator, RandomImpl};

use super::{FoliageShape, GrowingTree, distance_to_trunk};
use crate::generation::feature::features::tree::FoliageAttachment;
use crate::generation::proto_chunk::GenerationCache;

#[derive(Debug)]
pub struct DarkOakFoliagePlacer;

impl DarkOakFoliagePlacer {
    pub fn create_foliage<T: GenerationCache>(
        &self,
        tree: &mut GrowingTree<'_, T>,
        attachment: &FoliageAttachment,
        leaf_radius: i32,
        offset: i32,
    ) {
        let pos = attachment.pos.up_height(offset);
        let double_trunk = attachment.double_trunk;
        tree.place_leaves_row(self, pos, leaf_radius + 2, -1, double_trunk);
        if double_trunk {
            tree.place_leaves_row(self, pos, leaf_radius + 3, 0, double_trunk);
            tree.place_leaves_row(self, pos, leaf_radius + 2, 1, double_trunk);
            if tree.random.next_bool() {
                tree.place_leaves_row(self, pos, leaf_radius, 2, double_trunk);
            }
        } else {
            tree.place_leaves_row(self, pos, leaf_radius + 1, 0, double_trunk);
        }
    }
}

impl FoliageShape for DarkOakFoliagePlacer {
    fn should_skip_location_signed(
        &self,
        random: &mut RandomGenerator,
        dx: i32,
        y: i32,
        dz: i32,
        radius: i32,
        double_trunk: bool,
    ) -> bool {
        let is_edge = |side: i32| side == -radius || side >= radius;
        if y == 0 && double_trunk && is_edge(dx) && is_edge(dz) {
            return true;
        }
        let dx = distance_to_trunk(dx, double_trunk);
        let dz = distance_to_trunk(dz, double_trunk);
        self.should_skip_location(random, dx, y, dz, radius, double_trunk)
    }

    fn should_skip_location(
        &self,
        _random: &mut RandomGenerator,
        dx: i32,
        y: i32,
        dz: i32,
        radius: i32,
        double_trunk: bool,
    ) -> bool {
        if y == -1 && !double_trunk {
            dx == radius && dz == radius
        } else {
            y == 1 && dx + dz > radius * 2 - 2
        }
    }
}
