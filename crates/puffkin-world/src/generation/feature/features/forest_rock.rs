use crate::generation::block_predicate::BlockPredicate;
use crate::generation::proto_chunk::GenerationCache;
use crate::world::WorldPortalExt;
use puffkin_data::BlockState;
use puffkin_util::{
    math::position::BlockPos,
    random::{RandomGenerator, RandomImpl},
};

#[derive(Debug)]
pub struct ForestRockFeature {
    pub state: &'static BlockState,
    pub can_place_on: BlockPredicate,
}

impl ForestRockFeature {
    pub fn generate<T: GenerationCache>(
        &self,
        chunk: &mut T,
        block_registry: &dyn WorldPortalExt,
        random: &mut RandomGenerator,
        mut pos: BlockPos,
    ) -> bool {
        let lowest_y = i32::from(chunk.bottom_y()) + 3;
        while pos.0.y > lowest_y && !self.can_place_on.test(block_registry, chunk, &pos.down()) {
            pos = pos.down();
        }
        if pos.0.y <= lowest_y {
            return false;
        }

        for _ in 0..3 {
            let xr = random.next_bounded_i32(2);
            let yr = random.next_bounded_i32(2);
            let zr = random.next_bounded_i32(2);
            let threshold = (xr + yr + zr) as f32 * 0.333f32 + 0.5f32;
            let threshold_sq = threshold * threshold;

            let start = BlockPos::new(pos.0.x - xr, pos.0.y - yr, pos.0.z - zr);
            let end = BlockPos::new(pos.0.x + xr, pos.0.y + yr, pos.0.z + zr);

            for candidate in BlockPos::iterate(start, end) {
                let dx = (candidate.0.x - pos.0.x) as f32;
                let dy = (candidate.0.y - pos.0.y) as f32;
                let dz = (candidate.0.z - pos.0.z) as f32;
                if dx * dx + dy * dy + dz * dz <= threshold_sq {
                    chunk.set_block_state(&candidate.0, self.state);
                }
            }

            pos = pos.add(
                -1 + random.next_bounded_i32(2),
                -random.next_bounded_i32(2),
                -1 + random.next_bounded_i32(2),
            );
        }

        true
    }
}
