use puffkin_data::{Property, block_properties::Axis};
use puffkin_util::{
    math::{int_provider::IntProvider, position::BlockPos},
    random::{RandomGenerator, RandomImpl},
};

use super::{FoliageShape, GrowingTree};
use crate::generation::feature::features::tree::{FoliageAttachment, try_with_property};
use crate::generation::proto_chunk::GenerationCache;

#[derive(Debug)]
pub struct PoplarFoliagePlacer {
    pub height: IntProvider,
    pub side_hole_chance: f32,
}

/// The rows of one tree. They are rhombuses whose small corners all point the same way.
struct PoplarRows {
    side_hole_chance: f32,
    foliage_height: i32,
    flip_rhombus_shape: bool,
}

impl PoplarFoliagePlacer {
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
        let rows = PoplarRows {
            side_hole_chance: self.side_hole_chance,
            foliage_height,
            flip_rhombus_shape: tree.random.next_bool(),
        };

        tree.place_leaves_row(&rows, pos, radius - 2, foliage_height - 1, double_trunk);
        tree.place_leaves_row(&rows, pos, radius - 1, foliage_height - 2, double_trunk);
        tree.place_leaves_row(&rows, pos, radius - 1, foliage_height - 3, double_trunk);
        for y in (1..=foliage_height - 4).rev() {
            tree.place_leaves_row(&rows, pos, radius, y, double_trunk);
        }
        rows.replace_leaves_with_log(tree, pos, radius, foliage_height - 4, double_trunk);
        tree.place_leaves_row(&rows, pos, radius - 1, 0, double_trunk);
        tree.place_leaves_row(&rows, pos, (radius - 2).clamp(1, 2), -1, double_trunk);
    }
}

impl PoplarRows {
    fn replace_leaves_with_log<T: GenerationCache>(
        &self,
        tree: &mut GrowingTree<'_, T>,
        origin: BlockPos,
        radius: i32,
        y: i32,
        double_trunk: bool,
    ) {
        let last = radius + i32::from(double_trunk);
        for dx in -radius..=last {
            for dz in -radius..=last {
                let is_branch =
                    dz == 0 && radius - dx.abs() >= 4 || dx == 0 && radius - dz.abs() >= 4;
                if self.is_within_rhombus_shape(dx, y, dz, radius, 2) && is_branch {
                    let axis = if dz == 0 { Axis::X } else { Axis::Z };
                    Self::try_place_log(tree, origin.add(dx, y, dz), axis);
                }
            }
        }
    }

    fn try_place_log<T: GenerationCache>(tree: &mut GrowingTree<'_, T>, pos: BlockPos, axis: Axis) {
        let leaves = tree.state(&tree.feature.foliage_provider, pos);
        if GenerationCache::get_block_state(tree.level, &pos.0) == leaves.id {
            let log = tree.state(&tree.feature.trunk_provider, pos);
            tree.set_foliage(pos, try_with_property(log, Property::Axis(axis)));
        }
    }

    const fn is_partial_rhombus_shape(&self, y: i32) -> bool {
        self.foliage_height - 1 == y || self.foliage_height - 2 == y
    }

    const fn is_within_rhombus_shape(
        &self,
        dx: i32,
        y: i32,
        dz: i32,
        radius: i32,
        additional_side_removal: i32,
    ) -> bool {
        let is_small_corner = if self.flip_rhombus_shape {
            dx > 0 && dz > 0 || dz < 0 && dx < 0
        } else {
            dx > 0 && dz < 0 || dz > 0 && dx < 0
        };
        let corner_blocks_to_cut = if is_small_corner {
            radius - 1
        } else if self.is_partial_rhombus_shape(y) {
            radius + 1
        } else {
            radius
        };
        dx.abs() + dz.abs() <= radius * 2 - (corner_blocks_to_cut + additional_side_removal)
    }
}

impl FoliageShape for PoplarRows {
    fn should_skip_location_signed(
        &self,
        random: &mut RandomGenerator,
        dx: i32,
        y: i32,
        dz: i32,
        radius: i32,
        double_trunk: bool,
    ) -> bool {
        self.should_skip_location(random, dx, y, dz, radius, double_trunk)
    }

    fn should_skip_location(
        &self,
        random: &mut RandomGenerator,
        dx: i32,
        y: i32,
        dz: i32,
        radius: i32,
        _double_trunk: bool,
    ) -> bool {
        let is_edge = dx.abs() == radius || dz.abs() == radius;
        if self.is_partial_rhombus_shape(y) && is_edge {
            return true;
        }
        let additional_side_removal = i32::from(random.next_f32() <= self.side_hole_chance);
        !self.is_within_rhombus_shape(dx, y, dz, radius, additional_side_removal)
    }
}
