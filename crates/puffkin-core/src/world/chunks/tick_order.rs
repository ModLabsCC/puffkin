use puffkin_util::math::{chunk_order::vanilla_order, vector2::Vector2};
use rustc_hash::FxHashSet;

/// The chunks that tick entities, in the order of `ServerLevel.tickChunk`. The map has the ring
/// around them too, which only ticks blocks.
pub(in crate::world) fn ticking_order(active: &FxHashSet<Vector2<i32>>) -> Vec<Vector2<i32>> {
    let mut chunks: Vec<_> = active.iter().copied().collect();
    chunks.sort_unstable_by_key(|pos| (pos.x, pos.y));
    let mut known = active.clone();
    for i in 0..chunks.len() {
        let around = (-1..=1).flat_map(|dx| (-1..=1).map(move |dz| (dx, dz)));
        for (dx, dz) in around {
            let neighbour = chunks[i].add_raw(dx, dz);
            if known.insert(neighbour) {
                chunks.push(neighbour);
            }
        }
    }
    let mut order = vanilla_order(chunks);
    order.retain(|pos| active.contains(pos));
    order
}
