use puffkin_util::{math::position::BlockPos, random::RandomImpl};

use super::DecoratorContext;
use crate::generation::{block_state_provider::BlockStateProvider, proto_chunk::GenerationCache};

#[derive(Debug)]
pub struct AlterGroundTreeDecorator {
    pub provider: BlockStateProvider,
}

impl AlterGroundTreeDecorator {
    pub fn place<T: GenerationCache>(&self, context: &mut DecoratorContext<'_, T>) {
        let positions = context.lowest_trunk_or_root();
        let Some(min_y) = positions.first().map(|pos| pos.0.y) else {
            return;
        };

        for pos in positions.iter().filter(|pos| pos.0.y == min_y) {
            self.place_circle(context, pos.add(-1, 0, -1));
            self.place_circle(context, pos.add(2, 0, -1));
            self.place_circle(context, pos.add(-1, 0, 2));
            self.place_circle(context, pos.add(2, 0, 2));

            for _ in 0..5 {
                let placement = context.random.next_bounded_i32(64);
                let x = placement % 8;
                let z = placement / 8;
                if x == 0 || x == 7 || z == 0 || z == 7 {
                    self.place_circle(context, pos.add(-3 + x, 0, -3 + z));
                }
            }
        }
    }

    fn place_circle<T: GenerationCache>(
        &self,
        context: &mut DecoratorContext<'_, T>,
        pos: BlockPos,
    ) {
        for x in -2..=2i32 {
            for z in -2..=2i32 {
                if x.abs() != 2 || z.abs() != 2 {
                    self.place_block_at(context, pos.add(x, 0, z));
                }
            }
        }
    }

    fn place_block_at<T: GenerationCache>(
        &self,
        context: &mut DecoratorContext<'_, T>,
        pos: BlockPos,
    ) {
        for dy in (-3..=2).rev() {
            let cursor = pos.up_height(dy);
            if let Some(state) = self.provider.get_optional(
                context.block_registry,
                context.level,
                context.random,
                cursor,
            ) {
                context.set_block(cursor, state);
                break;
            }
            if !context.is_air(cursor) && dy < 0 {
                break;
            }
        }
    }
}
