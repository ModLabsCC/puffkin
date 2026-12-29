use puffkin_data::{Block, BlockDirection, BlockState, block_properties::CocoaLikeProperties};
use puffkin_util::random::RandomImpl;

use super::DecoratorContext;
use crate::generation::proto_chunk::GenerationCache;

#[derive(Debug)]
pub struct CocoaTreeDecorator {
    pub probability: f32,
}

impl CocoaTreeDecorator {
    pub fn place<T: GenerationCache>(&self, context: &mut DecoratorContext<'_, T>) {
        let logs = context.logs;
        if context.random.next_f32() >= self.probability || logs.is_empty() {
            return;
        }

        let tree_y = logs[0].0.y;
        for pos in logs.iter().filter(|pos| pos.0.y - tree_y <= 2) {
            for facing in BlockDirection::horizontal_worldgen() {
                if context.random.next_f32() > 0.25 {
                    continue;
                }
                let opposite = BlockDirection::from_cardinal_direction(facing).opposite();
                let cocoa_pos = pos.offset(opposite.to_offset());
                if context.is_air(cocoa_pos) {
                    let cocoa = CocoaLikeProperties {
                        age: context.random.next_bounded_i32(3) as u8,
                        facing,
                    };
                    let state = BlockState::from_id(cocoa.to_state_id(&Block::COCOA));
                    context.set_block(cocoa_pos, state);
                }
            }
        }
    }
}
