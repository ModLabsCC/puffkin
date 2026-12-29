use puffkin_data::BlockDirection;
use puffkin_util::random::RandomImpl;

use super::DecoratorContext;
use crate::generation::proto_chunk::GenerationCache;

#[derive(Debug)]
pub struct TrunkVineTreeDecorator;

impl TrunkVineTreeDecorator {
    pub fn place<T: GenerationCache>(context: &mut DecoratorContext<'_, T>) {
        for log in context.logs {
            for side in [
                BlockDirection::West,
                BlockDirection::East,
                BlockDirection::North,
                BlockDirection::South,
            ] {
                let pos = log.offset(side.to_offset());
                if context.random.next_bounded_i32(3) > 0 && context.is_air(pos) {
                    context.place_vine(pos, side.opposite());
                }
            }
        }
    }
}
