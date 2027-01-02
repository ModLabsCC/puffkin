//! Paths through a world for whoever is no mob, such as a player who is led somewhere.

use std::sync::Arc;

use puffkin_util::{
    math::{position::BlockPos, vector3::Vector3},
    random::RandomSource,
};

use super::{
    EvaluatorKind, PathFinder,
    node::{PathComputationType, PathType},
    node_evaluator::MobData,
    pathfinding_context::PathfindingContext,
    walk_node_evaluator::WalkNodeEvaluator,
};
use crate::world::World;

/// How far below a place the ground is looked for.
const DEEPEST: i32 = 64;
/// How many blocks are looked at, whatever a caller asks for.
const MOST_BLOCKS: usize = 200_000;
/// The longest part of a path without a place in between.
const LONGEST_LEG: usize = 32;
/// How close together the places are at which a straight line is tried.
const STEP: f64 = 0.25;

/// Who goes along a path.
#[derive(Clone, Copy, Debug)]
pub struct Walker {
    pub width: f32,
    pub height: f32,
    /// How many blocks it drops at once.
    pub max_fall: f32,
    /// Whether it goes through closed doors of wood.
    pub opens_doors: bool,
    pub swims: bool,
}

#[derive(Clone, Debug, Default)]
pub struct FoundPath {
    /// Where to go one after the other, each in a straight line from the last one. The place where it
    /// begins is missing.
    pub places: Vec<Vector3<f64>>,
    /// Whether it gets there. Otherwise it ends as close as it can.
    pub arrives: bool,
}

impl FoundPath {
    /// Finds the shortest path with the rules of mobs. It is there once it is `reach` blocks away, and
    /// gives up after it has looked at `most_blocks`. Chunks that are not loaded count as empty.
    ///
    /// None if there is no ground at the start. This takes a while for long paths, so don't call it on
    /// a thread that ticks.
    #[must_use]
    pub fn find(
        world: &Arc<World>,
        start: Vector3<f64>,
        destination: Vector3<f64>,
        walker: &Walker,
        reach: u32,
        most_blocks: usize,
    ) -> Option<Self> {
        let context = PathfindingContext::new(BlockPos::floored_v(start).0, world.clone());
        let (begin, is_in_water) = ground(&context, start, walker.swims)?;
        let end = ground(&context, destination, walker.swims)
            .map_or_else(|| BlockPos::floored_v(destination), |(end, _)| end);

        let position = Vector3::new(start.x, f64::from(begin.0.y), start.z);
        let mut data = MobData::new(position, walker.width, walker.height, 0.6);
        data.max_fall_distance = walker.max_fall;
        data.can_swim = walker.swims;
        data.is_in_water = is_in_water;
        data.min_y = world.get_bottom_y();
        data.sea_level = world.sea_level;
        for (path_type, malus) in [
            // Swimming takes about twice as long as walking.
            (PathType::Water, if walker.swims { 1.0 } else { -1.0 }),
            (PathType::WaterBorder, 0.0),
            (PathType::DangerFire, 2.0),
            (PathType::DamageFire, -1.0),
            (PathType::DangerOther, 1.0),
            (PathType::StickyHoney, 2.0),
        ] {
            data.set_pathfinding_malus(path_type, malus);
        }

        let mut walking = WalkNodeEvaluator::new();
        walking.base.can_open_doors = walker.opens_doors;
        walking.base.can_float = walker.swims;
        let mut evaluator = EvaluatorKind::Walk(walking);
        evaluator.prepare(context, data);
        let path = PathFinder::new(most_blocks.min(MOST_BLOCKS))
            .with_target_distance_multiplier(1.0)
            .find_path_single(
                &mut evaluator,
                &RandomSource::default(),
                end,
                f32::MAX,
                i32::try_from(reach).unwrap_or(i32::MAX),
                1.0,
            )?;
        let EvaluatorKind::Walk(mut walking) = evaluator else {
            return None;
        };
        let blocks: Vec<BlockPos> = path.get_nodes().iter().map(|node| node.pos).collect();
        Some(Self {
            places: straighten(&mut walking, &blocks, walker.width),
            arrives: path.can_reach(),
        })
    }

    /// How far it is along the path from the place where it begins.
    #[must_use]
    pub fn length(&self, start: Vector3<f64>) -> f64 {
        let legs = self.places.iter().scan(start, |from, to| {
            Some(
                std::mem::replace(from, *to)
                    .squared_distance_to_vec(to)
                    .sqrt(),
            )
        });
        legs.sum()
    }
}

/// The block in which somebody stands or swims who is at this place or in the air above it.
fn ground(
    context: &PathfindingContext,
    place: Vector3<f64>,
    swims: bool,
) -> Option<(BlockPos, bool)> {
    let top = BlockPos::floored_v(Vector3::new(place.x, place.y + 1.0, place.z));
    let mut above = top;
    for _ in 0..DEEPEST {
        let below = above.down();
        if swims && context.is_water(&below) {
            return Some((below, true));
        }
        if !context.is_air(&below) && !context.is_pathfindable(&below, PathComputationType::Land) {
            return Some((above, false));
        }
        above = below;
    }
    None
}

/// Mobs go from block to block, which makes corners on open ground. This leaves out the blocks between
/// two places if somebody of this width gets from one to the other in a straight line.
fn straighten(
    walking: &mut WalkNodeEvaluator,
    blocks: &[BlockPos],
    width: f32,
) -> Vec<Vector3<f64>> {
    let mut places = Vec::new();
    let mut from = 0;
    while from + 1 < blocks.len() {
        let furthest = blocks.len().min(from + LONGEST_LEG);
        let mut to = from + 1;
        while to + 1 < furthest && is_clear(walking, blocks[from], blocks[to + 1], width) {
            to += 1;
        }
        places.push(place_on(walking, blocks[to]));
        from = to;
    }
    places
}

fn place_on(walking: &WalkNodeEvaluator, block: BlockPos) -> Vector3<f64> {
    Vector3::new(
        f64::from(block.0.x) + 0.5,
        walking.get_floor_level(&block),
        f64::from(block.0.z) + 0.5,
    )
}

/// Whether everything between two places is the same kind of ground at the same height.
fn is_clear(walking: &mut WalkNodeEvaluator, from: BlockPos, to: BlockPos, width: f32) -> bool {
    if from.0.y != to.0.y {
        return false;
    }
    let kind = walking.get_cached_path_type(from.0);
    if !matches!(kind, PathType::Walkable | PathType::Water) {
        return false;
    }
    let (start, end) = (place_on(walking, from), place_on(walking, to));
    let (x, z) = (end.x - start.x, end.z - start.z);
    let steps = (x.hypot(z) / STEP).ceil().max(1.0);
    let half = f64::from(width) / 2.0;
    let mut last = None;
    (0..=steps as i32).all(|step| {
        let part = f64::from(step) / steps;
        let middle = (start.x + x * part, start.z + z * part);
        [(-half, -half), (-half, half), (half, -half), (half, half)]
            .into_iter()
            .all(|(west, north)| {
                let (x, z) = (middle.0 + west, middle.1 + north);
                let block = BlockPos::new(x.floor() as i32, from.0.y, z.floor() as i32);
                // The corners are in the same few blocks again and again.
                last.replace(block) == Some(block)
                    || walking.get_cached_path_type(block.0) == kind
                        && (walking.get_floor_level(&block) - start.y).abs() < 0.01
            })
    })
}
