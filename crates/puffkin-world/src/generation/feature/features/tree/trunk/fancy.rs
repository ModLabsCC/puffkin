use puffkin_data::block_properties::Axis;
use puffkin_util::{
    math::{position::BlockPos, vector3::Vector3},
    random::RandomImpl,
};

use super::{FoliageAttachment, GrowingTree};
use crate::generation::proto_chunk::GenerationCache;

#[derive(Debug)]
pub struct FancyTrunkPlacer;

/// Where a branch ends and the height at which it leaves the trunk.
struct FoliageCoords {
    pos: BlockPos,
    branch_base: i32,
}

impl FancyTrunkPlacer {
    pub fn place_trunk<T: GenerationCache>(
        tree: &mut GrowingTree<'_, T>,
        tree_height: i32,
        origin: BlockPos,
    ) -> Vec<FoliageAttachment> {
        let height = tree_height + 2;
        let trunk_height = (f64::from(height) * 0.618).floor() as i32;
        tree.place_below_trunk_block(origin.down());

        let clusters_per_y = ((1.382 + (f64::from(height) / 13.0).powi(2)).floor() as i32).min(1);
        let trunk_top = origin.0.y + trunk_height;
        let mut coords = vec![FoliageCoords {
            pos: origin.up_height(height - 5),
            branch_base: trunk_top,
        }];

        for relative_y in (0..=height - 5).rev() {
            let shape = Self::tree_shape(height, relative_y);
            if shape < 0.0 {
                continue;
            }
            for _ in 0..clusters_per_y {
                let radius = f64::from(shape) * (f64::from(tree.random.next_f32()) + 0.328);
                let angle = f64::from(tree.random.next_f32() * 2.0) * std::f64::consts::PI;
                let x = radius * angle.sin() + 0.5;
                let z = radius * angle.cos() + 0.5;
                let start = origin.add(x.floor() as i32, relative_y - 1, z.floor() as i32);
                if !Self::is_limb_free(tree, start, start.up_height(5)) {
                    continue;
                }

                let dx = origin.0.x - start.0.x;
                let dz = origin.0.z - start.0.z;
                let branch_height =
                    f64::from(start.0.y) - f64::from(dx * dx + dz * dz).sqrt() * 0.381;
                let branch_base = if branch_height > f64::from(trunk_top) {
                    trunk_top
                } else {
                    branch_height as i32
                };
                let base = BlockPos::new(origin.0.x, branch_base, origin.0.z);
                if Self::is_limb_free(tree, base, start) {
                    coords.push(FoliageCoords {
                        pos: start,
                        branch_base,
                    });
                }
            }
        }

        Self::place_limb(tree, origin, origin.up_height(trunk_height));
        let is_kept =
            |coord: &FoliageCoords| Self::trim_branches(height, coord.branch_base - origin.0.y);
        for coord in coords.iter().filter(|coord| is_kept(coord)) {
            let base = BlockPos::new(origin.0.x, coord.branch_base, origin.0.z);
            if base != coord.pos {
                Self::place_limb(tree, base, coord.pos);
            }
        }
        coords
            .iter()
            .filter(|coord| is_kept(coord))
            .map(|coord| FoliageAttachment::new(coord.pos, 0, false))
            .collect()
    }

    fn limb(start: BlockPos, end: BlockPos) -> impl Iterator<Item = BlockPos> {
        let delta = end.0 - start.0;
        let steps = Self::get_steps(delta);
        let step = |side: i32| side as f32 / steps as f32;
        let step = Vector3::new(step(delta.x), step(delta.y), step(delta.z));
        (0..=steps).map(move |i| {
            let along = |side: f32| (0.5f32 + i as f32 * side).floor() as i32;
            start.add(along(step.x), along(step.y), along(step.z))
        })
    }

    fn is_limb_free<T: GenerationCache>(
        tree: &GrowingTree<'_, T>,
        start: BlockPos,
        end: BlockPos,
    ) -> bool {
        start == end
            || Self::limb(start, end).all(|pos| tree.feature.trunk_placer.is_free(tree.level, pos))
    }

    fn place_limb<T: GenerationCache>(
        tree: &mut GrowingTree<'_, T>,
        start: BlockPos,
        end: BlockPos,
    ) {
        for pos in Self::limb(start, end) {
            tree.place_log_along(pos, Self::get_log_axis(start.0, pos.0));
        }
    }

    fn tree_shape(tree_height: i32, height: i32) -> f32 {
        if (height as f32) < (tree_height as f32) * 0.3f32 {
            return -1.0f32;
        }
        let f = (tree_height as f32) / 2.0f32;
        let g = f - (height as f32);
        let mut h = (f * f - g * g).sqrt();
        if g == 0.0f32 {
            h = f;
        } else if g.abs() >= f {
            return 0.0f32;
        }
        h * 0.5f32
    }

    fn get_steps(offset: Vector3<i32>) -> i32 {
        let x = offset.x.abs();
        let y = offset.y.abs();
        let z = offset.z.abs();
        x.max(y.max(z))
    }

    fn get_log_axis(branch_start: Vector3<i32>, branch_end: Vector3<i32>) -> Axis {
        let x = (branch_end.x - branch_start.x).abs();
        let z = (branch_end.z - branch_start.z).abs();
        let max = x.max(z);
        if max > 0 {
            if x == max { Axis::X } else { Axis::Z }
        } else {
            Axis::Y
        }
    }

    fn trim_branches(tree_height: i32, height: i32) -> bool {
        (height as f64) >= (tree_height as f64) * 0.2
    }
}
