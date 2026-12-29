use puffkin_data::BlockDirection;
use puffkin_util::{
    math::position::BlockPos,
    random::{RandomGenerator, RandomImpl},
};

use crate::{
    generation::{feature::placed_features::PlacedFeatureWrapper, proto_chunk::GenerationCache},
    world::WorldPortalExt,
};

#[derive(Debug)]
pub struct CoralTreeFeature {
    pub feature: PlacedFeatureWrapper,
}

impl CoralTreeFeature {
    #[expect(clippy::too_many_arguments)]
    pub fn generate<T: GenerationCache>(
        &self,
        chunk: &mut T,
        block_registry: &dyn WorldPortalExt,
        min_y: i16,
        height: u16,
        feature_name: puffkin_data::placed_feature::PlacedFeature,
        random: &mut RandomGenerator,
        mut pos: BlockPos,
    ) -> bool {
        let mut place = |random: &mut RandomGenerator, pos| {
            self.feature.generate(
                chunk,
                block_registry,
                min_y,
                height,
                feature_name,
                random,
                pos,
            )
        };

        let trunk_height = random.next_bounded_i32(3) + 1;
        for _ in 0..trunk_height {
            if !place(random, pos) {
                return true;
            }
            pos = pos.up();
        }

        let branches = random.next_bounded_i32(3) + 2;
        let mut directions = BlockDirection::horizontal_worldgen();
        random.shuffle(&mut directions);
        for direction in directions.into_iter().take(branches as usize) {
            let mut branch_pos = pos.offset(direction.to_offset());
            let branch_height = random.next_bounded_i32(5) + 2;
            let mut segment_length = 0;
            for i in 0..branch_height {
                if !place(random, branch_pos) {
                    break;
                }
                segment_length += 1;
                branch_pos = branch_pos.up();
                if i == 0 || segment_length >= 2 && random.next_f32() < 0.25 {
                    branch_pos = branch_pos.offset(direction.to_offset());
                    segment_length = 0;
                }
            }
        }
        true
    }
}
