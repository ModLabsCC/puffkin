use puffkin_data::{BlockDirection, BlockState, Property};
use puffkin_util::{
    math::{int_provider::IntProvider, position::BlockPos},
    random::{RandomGenerator, RandomImpl},
};

use super::{
    java_hash_set::JavaBlockPosHashSet,
    tree::{
        TreeFeature,
        decorator::{DecoratorContext, TreeDecorator},
        try_with_property,
    },
};
use crate::{
    generation::{block_state_provider::BlockStateProvider, proto_chunk::GenerationCache},
    world::WorldPortalExt,
};

const FALLEN_LOG_MAX_FALL_HEIGHT_TO_GROUND: i32 = 5;
const FALLEN_LOG_MAX_GROUND_GAP: i32 = 2;
const FALLEN_LOG_MAX_SPACE_FROM_STUMP: i32 = 2;
const STUMP_HEIGHT_PLUS_EMPTY_SPACE: i32 = 2;

#[derive(Debug)]
pub struct FallenTreeFeature {
    pub trunk_provider: BlockStateProvider,
    pub log_length: IntProvider,
    pub stump_decorators: Vec<TreeDecorator>,
    pub log_decorators: Vec<TreeDecorator>,
}

impl FallenTreeFeature {
    pub fn generate<T: GenerationCache>(
        &self,
        chunk: &mut T,
        block_registry: &dyn WorldPortalExt,
        random: &mut RandomGenerator,
        pos: BlockPos,
    ) -> bool {
        let stump = self.trunk_provider.get(random, pos, chunk, block_registry);
        Self::place_log(chunk, pos, stump);
        Self::decorate_logs(
            chunk,
            block_registry,
            random,
            &[pos],
            &self.stump_decorators,
        );

        let direction =
            BlockDirection::from_cardinal_direction(BlockDirection::random_horizontal(random));
        let log_length = self.log_length.get(random) - STUMP_HEIGHT_PLUS_EMPTY_SPACE;
        let space_from_stump = STUMP_HEIGHT_PLUS_EMPTY_SPACE
            + random.next_bounded_i32(FALLEN_LOG_MAX_SPACE_FROM_STUMP);
        let start = pos.offset_dir(direction.to_offset(), space_from_stump);
        let start = Self::fall_to_ground(chunk, start);
        let log: Vec<_> = (0..log_length)
            .map(|i| start.offset_dir(direction.to_offset(), i))
            .collect();
        if Self::can_place_entire_fallen_log(chunk, &log) {
            let mut logs = JavaBlockPosHashSet::new();
            for pos in log {
                let state = self.trunk_provider.get(random, pos, chunk, block_registry);
                let state = try_with_property(state, Property::Axis(direction.to_axis()));
                Self::place_log(chunk, pos, state);
                logs.insert(pos);
            }
            let logs = logs.into_vec();
            Self::decorate_logs(chunk, block_registry, random, &logs, &self.log_decorators);
        }
        true
    }

    fn place_log<T: GenerationCache>(chunk: &mut T, pos: BlockPos, state: &BlockState) {
        chunk.set_block_state(&pos.0, state);
        chunk.mark_above_for_post_processing(pos);
    }

    /// Vanilla `setGroundHeightForFallenLogStartPos`.
    fn fall_to_ground<T: GenerationCache>(chunk: &T, pos: BlockPos) -> BlockPos {
        (0..=FALLEN_LOG_MAX_FALL_HEIGHT_TO_GROUND)
            .map(|fallen| pos.up_height(1 - fallen))
            .find(|pos| {
                TreeFeature::valid_tree_pos(chunk, *pos) && Self::is_over_solid_ground(chunk, *pos)
            })
            .unwrap_or_else(|| pos.down_height(FALLEN_LOG_MAX_FALL_HEIGHT_TO_GROUND))
    }

    fn can_place_entire_fallen_log<T: GenerationCache>(chunk: &T, log: &[BlockPos]) -> bool {
        let mut gap_in_ground = 0;
        for &pos in log {
            if !TreeFeature::valid_tree_pos(chunk, pos) {
                return false;
            }
            if Self::is_over_solid_ground(chunk, pos) {
                gap_in_ground = 0;
            } else {
                gap_in_ground += 1;
                if gap_in_ground > FALLEN_LOG_MAX_GROUND_GAP {
                    return false;
                }
            }
        }
        true
    }

    fn is_over_solid_ground<T: GenerationCache>(chunk: &T, pos: BlockPos) -> bool {
        GenerationCache::get_block_state(chunk, &pos.down().0)
            .to_state()
            .is_side_solid(BlockDirection::Up)
    }

    fn decorate_logs<T: GenerationCache>(
        chunk: &mut T,
        block_registry: &dyn WorldPortalExt,
        random: &mut RandomGenerator,
        logs: &[BlockPos],
        decorators: &[TreeDecorator],
    ) {
        let mut context = DecoratorContext::new(chunk, block_registry, random, logs, &[], &[]);
        for decorator in decorators {
            decorator.place(&mut context);
        }
    }
}
