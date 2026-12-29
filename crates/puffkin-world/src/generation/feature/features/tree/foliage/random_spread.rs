use puffkin_util::{math::int_provider::IntProvider, random::RandomImpl};

use super::GrowingTree;
use crate::generation::feature::features::tree::FoliageAttachment;
use crate::generation::proto_chunk::GenerationCache;

#[derive(Debug)]
pub struct RandomSpreadFoliagePlacer {
    pub foliage_height: IntProvider,
    pub leaf_placement_attempts: i32,
}

impl RandomSpreadFoliagePlacer {
    pub fn create_foliage<T: GenerationCache>(
        &self,
        tree: &mut GrowingTree<'_, T>,
        attachment: &FoliageAttachment,
        foliage_height: i32,
        leaf_radius: i32,
    ) {
        for _ in 0..self.leaf_placement_attempts {
            let mut spread =
                |max: i32| tree.random.next_bounded_i32(max) - tree.random.next_bounded_i32(max);
            let dx = spread(leaf_radius);
            let dy = spread(foliage_height);
            let dz = spread(leaf_radius);
            tree.try_place_leaf(attachment.pos.add(dx, dy, dz));
        }
    }
}
