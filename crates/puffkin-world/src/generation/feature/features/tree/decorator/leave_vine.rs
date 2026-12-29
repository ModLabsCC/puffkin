use puffkin_data::BlockDirection;
use puffkin_util::{math::position::BlockPos, random::RandomImpl};

use super::DecoratorContext;
use crate::generation::proto_chunk::GenerationCache;

/// How many vines hang below the one next to a leaf at most.
const MAX_HANGING_VINES: i32 = 4;

#[derive(Debug)]
pub struct LeavesVineTreeDecorator {
    pub probability: f32,
}

impl LeavesVineTreeDecorator {
    pub fn place<T: GenerationCache>(&self, context: &mut DecoratorContext<'_, T>) {
        for leaf in context.leaves {
            for side in [
                BlockDirection::West,
                BlockDirection::East,
                BlockDirection::North,
                BlockDirection::South,
            ] {
                let pos = leaf.offset(side.to_offset());
                if context.random.next_f32() < self.probability && context.is_air(pos) {
                    Self::add_hanging_vine(context, pos, side.opposite());
                }
            }
        }
    }

    fn add_hanging_vine<T: GenerationCache>(
        context: &mut DecoratorContext<'_, T>,
        pos: BlockPos,
        direction: BlockDirection,
    ) {
        context.place_vine(pos, direction);
        for dy in 1..=MAX_HANGING_VINES {
            let below = pos.down_height(dy);
            if !context.is_air(below) {
                break;
            }
            context.place_vine(below, direction);
        }
    }
}
