use puffkin_util::random::{RandomGenerator, RandomImpl};

use super::{FoliageShape, GrowingTree, is_outside_round_row};
use crate::generation::feature::features::tree::FoliageAttachment;
use crate::generation::proto_chunk::GenerationCache;

#[derive(Debug)]
pub struct MegaJungleFoliagePlacer {
    pub height: i32,
}

impl MegaJungleFoliagePlacer {
    pub fn create_foliage<T: GenerationCache>(
        &self,
        tree: &mut GrowingTree<'_, T>,
        attachment: &FoliageAttachment,
        foliage_height: i32,
        leaf_radius: i32,
        offset: i32,
    ) {
        let leaf_height = if attachment.double_trunk {
            foliage_height
        } else {
            1 + tree.random.next_bounded_i32(2)
        };
        for y in (offset - leaf_height..=offset).rev() {
            let radius = leaf_radius + attachment.radius_offset + 1 - y;
            tree.place_leaves_row(self, attachment.pos, radius, y, attachment.double_trunk);
        }
    }
}

impl FoliageShape for MegaJungleFoliagePlacer {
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
