//! Runs random ticks in parallel without two of them changing the same block.

use puffkin_profiler::scope::Tag;
use puffkin_util::math::vector2::Vector2;
use puffkin_world::level::RandomTickSample;
use rayon::prelude::*;

/// The ticks in a square of this many chunks run one after another, and squares that touch each
/// other take turns. So at least 32 blocks lie between two ticks that run at the same time, and
/// each can read and change blocks up to 16 blocks away. The largest tree of a sapling needs about
/// 10, redstone dust that loses its power 15.
const REGION_CHUNKS: i32 = 2;

const fn region(tick: &RandomTickSample) -> Vector2<i32> {
    let chunk = tick.position.chunk_position();
    Vector2::new(
        chunk.x.div_euclid(REGION_CHUNKS),
        chunk.y.div_euclid(REGION_CHUNKS),
    )
}

/// Regions with the same turn never touch, not even at a corner.
const fn turn(tick: &RandomTickSample) -> (i32, i32) {
    let region = region(tick);
    (region.x & 1, region.y & 1)
}

pub(super) fn run(ticks: &mut [RandomTickSample], tick: impl Fn(RandomTickSample) + Sync) {
    // Stable, so that the ticks of a chunk stay in vanilla's order.
    ticks.par_sort_by_key(|tick| {
        let region = region(tick);
        (turn(tick), region.x, region.y)
    });
    let tag = Tag::current();
    for ticks in ticks.chunk_by(|a, b| turn(a) == turn(b)) {
        ticks
            .par_chunk_by(|a, b| region(a) == region(b))
            .for_each(|ticks| {
                let _scope = tag.enter();
                ticks.iter().copied().for_each(&tick);
            });
    }
}
