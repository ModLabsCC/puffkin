use rustc_hash::FxHashSet;

use super::{
    boundingbox::BoundingBox,
    position::BlockPos,
    vector3::{Axis, Vector3},
};

/// Moves shorter than this only visit the blocks at the target.
const MIN_TRAVEL: f64 = 1.0e-5f32 as f64;

/// The order in which vanilla resolves a move axis by axis (`Direction.axisStepOrder`).
#[must_use]
pub const fn axis_step_order(movement: Vector3<f64>) -> [Axis; 3] {
    if movement.x.abs() < movement.z.abs() {
        [Axis::Y, Axis::Z, Axis::X]
    } else {
        [Axis::Y, Axis::X, Axis::Z]
    }
}

/// The blocks between two corners, starting at the end `direction` comes from
/// (`BlockPos.betweenCornersInDirection`).
pub fn between_corners_in_direction(
    first: BlockPos,
    second: BlockPos,
    direction: Vector3<f64>,
) -> impl Iterator<Item = BlockPos> {
    let ordered = |axis: Axis| {
        let (a, b) = (first.0.get_axis(axis), second.0.get_axis(axis));
        let (min, max) = (a.min(b), a.max(b));
        let backwards = direction.get_axis(axis) < 0.0;
        (min..=max).map(move |value| {
            if backwards {
                max - (value - min)
            } else {
                value
            }
        })
    };
    let [outer, middle, inner] = axis_step_order(direction);
    let (middle_range, inner_range) = (ordered(middle), ordered(inner));
    ordered(outer).flat_map(move |a| {
        let inner_range = inner_range.clone();
        middle_range.clone().flat_map(move |b| {
            inner_range.clone().map(move |c| {
                let mut pos = Vector3::new(0, 0, 0);
                pos.set_axis(outer, a);
                pos.set_axis(middle, b);
                pos.set_axis(inner, c);
                BlockPos(pos)
            })
        })
    })
}

/// Visits every block a box touches on its way, together with the step it is reached in, until
/// `visitor` returns `false` (`BlockGetter.forEachBlockIntersectedBetween`). Returns whether all
/// blocks were visited.
pub fn for_each_block_intersected_between(
    from: Vector3<f64>,
    to: Vector3<f64>,
    box_at_target: &BoundingBox,
    mut visitor: impl FnMut(BlockPos, i32) -> bool,
) -> bool {
    let travel = to - from;
    if travel.length_squared() < MIN_TRAVEL * MIN_TRAVEL {
        return BlockPos::iterate(
            BlockPos::floored_v(box_at_target.min),
            BlockPos::floored_v(box_at_target.max),
        )
        .all(|pos| visitor(pos, 0));
    }

    let box_at_start = box_at_target.shift(travel * -1.0);
    let start = [box_at_start.min, box_at_start.max].map(BlockPos::floored_v);
    let target = [box_at_target.min, box_at_target.max].map(BlockPos::floored_v);
    if !between_corners_in_direction(start[0], start[1], travel).all(|pos| visitor(pos, 0)) {
        return false;
    }
    if start == target {
        // Every block on the way is already one of these.
        return true;
    }

    // A shrunk box can be inside out.
    let is_at_start = |pos: &BlockPos| {
        [Axis::X, Axis::Y, Axis::Z].into_iter().all(|axis| {
            let (a, b) = (start[0].0.get_axis(axis), start[1].0.get_axis(axis));
            (a.min(b)..=a.max(b)).contains(&pos.0.get_axis(axis))
        })
    };
    // The blocks on the way that are not at the start.
    let mut visited = FxHashSet::default();
    let is_new = |pos| !is_at_start(&pos) && visited.insert(pos);
    let Some(steps) = visit_blocks_along_travel(is_new, travel, box_at_target, &mut visitor) else {
        return false;
    };

    between_corners_in_direction(target[0], target[1], travel)
        .all(|pos| is_at_start(&pos) || visited.contains(&pos) || visitor(pos, steps + 1))
}

/// Follows the corner that is furthest ahead and visits the blocks of the box behind it
/// (`BlockGetter.addCollisionsAlongTravel`). Returns the number of steps, or `None` if the
/// visitor stopped. `is_new` tells whether a block was not visited before.
fn visit_blocks_along_travel(
    mut is_new: impl FnMut(BlockPos) -> bool,
    travel: Vector3<f64>,
    box_at_target: &BoundingBox,
    visitor: &mut impl FnMut(BlockPos, i32) -> bool,
) -> Option<i32> {
    const AXES: [Axis; 3] = [Axis::X, Axis::Y, Axis::Z];

    let size = box_at_target.max - box_at_target.min;
    let corner = furthest_corner(travel);
    let to_corner = box_at_target.get_center() + size.multiply(corner.x, corner.y, corner.z) * 0.5;
    let from_corner = to_corner - travel;

    let mut block = BlockPos::floored_v(from_corner);
    let mut step_length = [f64::MAX; 3];
    let mut next = [f64::MAX; 3];
    for axis in AXES {
        let speed = travel.get_axis(axis);
        if speed == 0.0 {
            continue;
        }
        let start = from_corner.get_axis(axis);
        let fraction = start - start.floor();
        let index = axis as usize;
        step_length[index] = 1.0 / speed.abs();
        next[index] = step_length[index]
            * if speed > 0.0 {
                1.0 - fraction
            } else {
                fraction
            };
    }

    let mut steps = 0;
    while next.iter().any(|&time| time <= 1.0) {
        let axis = if next[0] < next[1] {
            if next[0] < next[2] { Axis::X } else { Axis::Z }
        } else if next[1] < next[2] {
            Axis::Y
        } else {
            Axis::Z
        };
        let sign = if travel.get_axis(axis) > 0.0 { 1 } else { -1 };
        block.0.set_axis(axis, block.0.get_axis(axis) + sign);
        next[axis as usize] += step_length[axis as usize];

        let block_box = BoundingBox::from_block(&block);
        let Some(hit) = block_box.clip(from_corner, to_corner) else {
            continue;
        };
        steps += 1;

        let mut opposite = block;
        for axis in AXES {
            let hit = hit.get_axis(axis).clamp(
                block_box.min.get_axis(axis) + MIN_TRAVEL,
                block_box.max.get_axis(axis) - MIN_TRAVEL,
            );
            let behind = hit - size.get_axis(axis) * corner.get_axis(axis);
            opposite.0.set_axis(axis, behind.floor() as i32);
        }
        for pos in between_corners_in_direction(block, opposite, travel) {
            if is_new(pos) && !visitor(pos, steps) {
                return None;
            }
        }
    }
    Some(steps)
}

/// The box corner to follow for a move in `direction`, as signs (`BlockGetter.getFurthestCorner`).
fn furthest_corner(direction: Vector3<f64>) -> Vector3<f64> {
    let sign = |value: f64| if value >= 0.0 { 1.0 } else { -1.0 };
    let (x, y, z) = (direction.x.abs(), direction.y.abs(), direction.z.abs());
    let signs = Vector3::new(sign(direction.x), sign(direction.y), sign(direction.z));
    if x <= y && x <= z {
        Vector3::new(-signs.x, -signs.z, signs.y)
    } else if y <= z {
        Vector3::new(signs.z, -signs.y, -signs.x)
    } else {
        Vector3::new(-signs.y, signs.x, -signs.z)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use crate::random::{RandomImpl, legacy_rand::LegacyRand};

    fn visited(from: Vector3<f64>, to: Vector3<f64>, width: f64) -> Vec<(BlockPos, i32)> {
        let half = Vector3::new(width / 2.0, 0.0, width / 2.0);
        let target = BoundingBox::new(to - half, to + half + Vector3::new(0.0, 0.25, 0.0));
        let mut blocks = Vec::new();
        assert!(for_each_block_intersected_between(
            from,
            to,
            &target,
            |pos, step| {
                blocks.push((pos, step));
                true
            }
        ));
        blocks
    }

    #[test]
    fn a_fast_move_visits_the_blocks_between_start_and_end_in_order() {
        let blocks = visited(
            Vector3::new(0.5, 0.5, 0.5),
            Vector3::new(4.5, 0.5, 0.5),
            0.25,
        );
        let expected: Vec<_> = (0..=4).map(|x| (BlockPos::new(x, 0, 0), x)).collect();
        assert_eq!(blocks, expected);

        let back = visited(
            Vector3::new(4.5, 0.5, 0.5),
            Vector3::new(0.5, 0.5, 0.5),
            0.25,
        );
        let positions: Vec<_> = back.iter().map(|(pos, _)| pos.0.x).collect();
        assert_eq!(positions, [4, 3, 2, 1, 0]);
    }

    #[test]
    fn a_move_inside_its_blocks_visits_them_once_from_behind() {
        let blocks = visited(
            Vector3::new(1.02, 0.5, 0.5),
            Vector3::new(0.98, 0.5, 0.5),
            0.5,
        );
        assert_eq!(
            blocks,
            [(BlockPos::new(1, 0, 0), 0), (BlockPos::new(0, 0, 0), 0)]
        );
    }

    /// No block comes twice, not even if the box is so thin that shrinking turned it inside out.
    #[test]
    fn a_move_visits_every_block_once() {
        let mut random = LegacyRand::from_seed(1);
        for round in 0..20_000 {
            let mut position = || random.next_f64() * 6.0 - 3.0;
            let from = Vector3::new(position(), position(), position());
            let to = Vector3::new(position(), position(), position());
            let width = [-2.0e-5, 0.25, 0.98, 1.0, 2.5][round % 5];
            let blocks = visited(from, to, width);
            let positions: HashSet<_> = blocks.iter().map(|(pos, _)| *pos).collect();
            assert_eq!(positions.len(), blocks.len(), "from {from:?} to {to:?}");
            assert!(positions.contains(&BlockPos::floored_v(from)));
            assert!(positions.contains(&BlockPos::floored_v(to)));
            assert!(blocks.is_sorted_by_key(|(_, step)| *step));
        }
    }

    #[test]
    fn a_visitor_can_stop_the_walk() {
        let to = Vector3::new(9.5, 0.5, 0.5);
        let target = BoundingBox::new(to - Vector3::new(0.1, 0.1, 0.1), to);
        let mut last = 0;
        let finished = for_each_block_intersected_between(
            Vector3::new(0.5, 0.5, 0.5),
            to,
            &target,
            |pos, _| {
                last = pos.0.x;
                last < 3
            },
        );
        assert!(!finished);
        assert_eq!(last, 3);
    }
}
