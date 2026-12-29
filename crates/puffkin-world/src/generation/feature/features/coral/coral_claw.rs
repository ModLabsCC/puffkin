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
pub struct CoralClawFeature {
    pub feature: PlacedFeatureWrapper,
}

impl CoralClawFeature {
    #[expect(clippy::too_many_arguments)]
    pub fn generate<T: GenerationCache>(
        &self,
        chunk: &mut T,
        block_registry: &dyn WorldPortalExt,
        min_y: i16,
        height: u16,
        feature_name: puffkin_data::placed_feature::PlacedFeature,
        random: &mut RandomGenerator,
        origin: BlockPos,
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
        if !place(random, origin) {
            return false;
        }

        let claw_direction =
            BlockDirection::from_cardinal_direction(BlockDirection::random_horizontal(random));
        let branches = random.next_bounded_i32(2) + 2;
        let mut directions = [
            claw_direction,
            claw_direction.rotate_clockwise(),
            claw_direction.rotate_counter_clockwise(),
        ];
        random.shuffle(&mut directions);

        for branch_direction in directions.into_iter().take(branches as usize) {
            let sideway_length = random.next_bounded_i32(2) + 1;
            let mut pos = origin.offset(branch_direction.to_offset());
            let (segment_direction, inway_length) = if branch_direction == claw_direction {
                (claw_direction, random.next_bounded_i32(3) + 2)
            } else {
                pos = pos.up();
                let segment_direction = if random.next_bounded_i32(2) == 0 {
                    branch_direction
                } else {
                    BlockDirection::Up
                };
                (segment_direction, random.next_bounded_i32(3) + 3)
            };

            for _ in 0..sideway_length {
                if !place(random, pos) {
                    break;
                }
                pos = pos.offset(segment_direction.to_offset());
            }
            pos = pos.offset(segment_direction.opposite().to_offset()).up();
            for _ in 0..inway_length {
                pos = pos.offset(claw_direction.to_offset());
                if !place(random, pos) {
                    break;
                }
                if random.next_f32() < 0.25 {
                    pos = pos.up();
                }
            }
        }
        true
    }
}
