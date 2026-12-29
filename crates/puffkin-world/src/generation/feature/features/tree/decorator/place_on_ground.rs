use puffkin_data::Block;
use puffkin_util::{
    HeightMap,
    math::{block_box::BlockBox, position::BlockPos},
    random::RandomImpl,
};

use super::DecoratorContext;
use crate::generation::{block_state_provider::BlockStateProvider, proto_chunk::GenerationCache};

#[derive(Debug)]
pub struct PlaceOnGroundTreeDecorator {
    pub tries: i32,
    pub radius: i32,
    pub height: i32,
    pub block_state_provider: BlockStateProvider,
}

impl PlaceOnGroundTreeDecorator {
    pub fn place<T: GenerationCache>(&self, context: &mut DecoratorContext<'_, T>) {
        let positions = context.lowest_trunk_or_root();
        let Some(origin) = positions.first().map(|pos| pos.0) else {
            return;
        };

        let (mut min, mut max) = (origin, origin);
        for pos in positions.iter().filter(|pos| pos.0.y == origin.y) {
            min.x = min.x.min(pos.0.x);
            max.x = max.x.max(pos.0.x);
            min.z = min.z.min(pos.0.z);
            max.z = max.z.max(pos.0.z);
        }
        let area = BlockBox::new(min.x, min.y, min.z, max.x, max.y, max.z).expand(
            self.radius,
            self.height,
            self.radius,
        );

        for _ in 0..self.tries {
            let pos = BlockPos::new(
                context.random.next_inbetween_i32(area.min.x, area.max.x),
                context.random.next_inbetween_i32(area.min.y, area.max.y),
                context.random.next_inbetween_i32(area.min.z, area.max.z),
            );
            self.attempt_to_place_block_above(context, pos);
        }
    }

    fn attempt_to_place_block_above<T: GenerationCache>(
        &self,
        context: &mut DecoratorContext<'_, T>,
        pos: BlockPos,
    ) {
        let above = pos.up();
        let ground = GenerationCache::get_block_state(context.level, &pos.0).to_state();
        if (context.is_air(above) || context.block_id(above) == Block::VINE)
            && ground.is_solid_render()
            && context
                .level
                .get_top_y(&HeightMap::MotionBlockingNoLeaves, pos.0.x, pos.0.z)
                <= above.0.y
        {
            context.place_from(above, &self.block_state_provider);
        }
    }
}
