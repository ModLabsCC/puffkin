use puffkin_data::BlockDirection;
use puffkin_util::random::RandomImpl;

use super::DecoratorContext;
use crate::generation::{block_state_provider::BlockStateProvider, proto_chunk::GenerationCache};

#[derive(Debug)]
pub struct AttachedToLogsTreeDecorator {
    pub probability: f32,
    pub block_provider: BlockStateProvider,
    pub directions: Vec<BlockDirection>,
}

impl AttachedToLogsTreeDecorator {
    pub fn place<T: GenerationCache>(&self, context: &mut DecoratorContext<'_, T>) {
        let mut logs = context.logs.to_vec();
        context.random.shuffle(&mut logs);

        for log_pos in logs {
            let direction = context
                .random
                .next_bounded_i32(self.directions.len() as i32);
            let placement_pos = log_pos.offset(self.directions[direction as usize].to_offset());
            if context.random.next_f32() <= self.probability && context.is_air(placement_pos) {
                context.place_from(placement_pos, &self.block_provider);
            }
        }
    }
}
