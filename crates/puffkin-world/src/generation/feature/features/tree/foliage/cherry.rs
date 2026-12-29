use puffkin_util::{
    math::{int_provider::IntProvider, position::BlockPos},
    random::{RandomGenerator, RandomImpl},
};

use super::{FoliageShape, GrowingTree, HORIZONTAL};
use crate::generation::feature::features::tree::FoliageAttachment;
use crate::generation::proto_chunk::GenerationCache;

/// How far from the trunk leaves can still hang down.
const MAX_HANGING_LEAVES_DISTANCE: i32 = 7;

#[derive(Debug)]
pub struct CherryFoliagePlacer {
    pub height: IntProvider,
    pub wide_bottom_layer_hole_chance: f32,
    pub corner_hole_chance: f32,
    pub hanging_leaves_chance: f32,
    pub hanging_leaves_extension_chance: f32,
}

impl CherryFoliagePlacer {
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
        let radius = leaf_radius + attachment.radius_offset - 1;
        tree.place_leaves_row(self, pos, radius - 2, foliage_height - 3, double_trunk);
        tree.place_leaves_row(self, pos, radius - 1, foliage_height - 4, double_trunk);
        for y in (0..=foliage_height - 5).rev() {
            tree.place_leaves_row(self, pos, radius, y, double_trunk);
        }
        self.place_leaves_row_with_hanging_leaves_below(tree, pos, radius, -1, double_trunk);
        self.place_leaves_row_with_hanging_leaves_below(tree, pos, radius - 1, -2, double_trunk);
    }

    fn place_leaves_row_with_hanging_leaves_below<T: GenerationCache>(
        &self,
        tree: &mut GrowingTree<'_, T>,
        origin: BlockPos,
        radius: i32,
        y: i32,
        double_trunk: bool,
    ) {
        tree.place_leaves_row(self, origin, radius, y, double_trunk);

        let offset = i32::from(double_trunk);
        let log_pos = origin.down();
        for along_edge in HORIZONTAL {
            let to_edge = along_edge.rotate_clockwise();
            let offset_to_edge = radius + if to_edge.positive() { offset } else { 0 };
            let start = origin
                .up_height(y - 1)
                .offset_dir(to_edge.to_offset(), offset_to_edge);

            for offset_along_edge in -radius..radius + offset {
                let pos = start.offset_dir(along_edge.to_offset(), offset_along_edge);
                if tree.foliage.contains(&pos.up())
                    && Self::try_place_extension(tree, self.hanging_leaves_chance, log_pos, pos)
                {
                    Self::try_place_extension(
                        tree,
                        self.hanging_leaves_extension_chance,
                        log_pos,
                        pos.down(),
                    );
                }
            }
        }
    }

    fn try_place_extension<T: GenerationCache>(
        tree: &mut GrowingTree<'_, T>,
        chance: f32,
        log_pos: BlockPos,
        pos: BlockPos,
    ) -> bool {
        pos.manhattan_distance(log_pos) < MAX_HANGING_LEAVES_DISTANCE
            && tree.random.next_f32() <= chance
            && tree.try_place_leaf(pos)
    }
}

impl FoliageShape for CherryFoliagePlacer {
    fn should_skip_location(
        &self,
        random: &mut RandomGenerator,
        dx: i32,
        y: i32,
        dz: i32,
        radius: i32,
        _double_trunk: bool,
    ) -> bool {
        if y == -1
            && (dx == radius || dz == radius)
            && random.next_f32() < self.wide_bottom_layer_hole_chance
        {
            return true;
        }

        let corner = dx == radius && dz == radius;
        let wide_layer = radius > 2;
        if wide_layer {
            corner || dx + dz > radius * 2 - 2 && random.next_f32() < self.corner_hole_chance
        } else {
            corner && random.next_f32() < self.corner_hole_chance
        }
    }
}
