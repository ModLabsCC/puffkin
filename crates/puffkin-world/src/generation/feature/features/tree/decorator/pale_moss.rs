use puffkin_data::{
    Block, BlockState, block_properties::PaleHangingMossLikeProperties,
    configured_feature::ConfiguredFeature, placed_feature::PlacedFeature,
};
use puffkin_util::{math::position::BlockPos, random::RandomImpl};

use super::DecoratorContext;
use crate::generation::feature::configured_features::CONFIGURED_FEATURES;
use crate::generation::proto_chunk::GenerationCache;

#[derive(Debug)]
pub struct PaleMossTreeDecorator {
    pub leaves_probability: f32,
    pub trunk_probability: f32,
    pub ground_probability: f32,
}

impl PaleMossTreeDecorator {
    pub fn place<T: GenerationCache>(&self, context: &mut DecoratorContext<'_, T>) {
        let mut logs = context.logs.to_vec();
        context.random.shuffle(&mut logs);
        let Some(origin) = logs.iter().min_by_key(|pos| pos.0.y) else {
            return;
        };

        if context.random.next_f32() < self.ground_probability
            && let Some(moss_patch) = CONFIGURED_FEATURES.get(&ConfiguredFeature::PaleMossPatch)
        {
            let (min_y, height) = (context.level.bottom_y(), context.level.height());
            moss_patch.generate(
                context.level,
                context.block_registry,
                min_y,
                height,
                PlacedFeature::PaleMossPatch,
                context.random,
                origin.up(),
            );
        }
        for pos in context.logs {
            if context.random.next_f32() < self.trunk_probability && context.is_air(pos.down()) {
                Self::add_moss_hanger(context, pos.down());
            }
        }
        for pos in context.leaves {
            if context.random.next_f32() < self.leaves_probability && context.is_air(pos.down()) {
                Self::add_moss_hanger(context, pos.down());
            }
        }
    }

    fn add_moss_hanger<T: GenerationCache>(
        context: &mut DecoratorContext<'_, T>,
        mut pos: BlockPos,
    ) {
        while context.is_air(pos.down()) && context.random.next_f32() >= 0.5 {
            Self::place_moss(context, pos, false);
            pos = pos.down();
        }
        Self::place_moss(context, pos, true);
    }

    fn place_moss<T: GenerationCache>(
        context: &mut DecoratorContext<'_, T>,
        pos: BlockPos,
        tip: bool,
    ) {
        let moss = PaleHangingMossLikeProperties { tip };
        let state = BlockState::from_id(moss.to_state_id(&Block::PALE_HANGING_MOSS));
        context.set_block(pos, state);
    }
}
