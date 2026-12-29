use puffkin_data::{
    Block, BlockDirection, BlockState,
    block_properties::{HorizontalFacing, ShelfMushroomLikeProperties},
};
use puffkin_util::{math::position::BlockPos, random::RandomImpl};

use super::DecoratorContext;
use crate::generation::proto_chunk::GenerationCache;

const MIN_HEIGHT_OFFSET: i32 = 1;
const MAX_HEIGHT_OFFSET: i32 = 4;
const PER_SIDE_PLACEMENT_CHANCE: f32 = 0.25;
const MAX_AGE_EXCLUSIVE: i32 = 2;

#[derive(Debug)]
pub struct ShelfMushroomTreeDecorator {
    pub probability: f32,
}

impl ShelfMushroomTreeDecorator {
    pub fn place<T: GenerationCache>(&self, context: &mut DecoratorContext<'_, T>) {
        if context.random.next_f32() >= self.probability {
            return;
        }
        let (Some(first), Some(last)) = (context.logs.first(), context.logs.last()) else {
            return;
        };
        if first.0.y == last.0.y {
            Self::place_on_fallen_log(context, first.0.x != last.0.x);
        } else {
            Self::place_on_standing_tree(context, first.0.y);
        }
    }

    fn place_on_standing_tree<T: GenerationCache>(
        context: &mut DecoratorContext<'_, T>,
        tree_base_y: i32,
    ) {
        let first = BlockDirection::random_horizontal(context.random);
        let directions = [first, first.rotate_clockwise()];
        for log_pos in context.logs {
            if !(MIN_HEIGHT_OFFSET..=MAX_HEIGHT_OFFSET).contains(&(log_pos.0.y - tree_base_y)) {
                continue;
            }
            for facing in directions {
                let pos = log_pos.offset(facing.to_offset());
                if context.random.next_f32() <= PER_SIDE_PLACEMENT_CHANCE
                    && Self::is_replaceable_with_shelf_mushroom(context, pos)
                    && !Self::has_shelf_mushroom_at(context, pos.down())
                {
                    Self::place_mushroom(context, pos, facing);
                    break;
                }
            }
        }
    }

    fn place_on_fallen_log<T: GenerationCache>(
        context: &mut DecoratorContext<'_, T>,
        lies_along_x: bool,
    ) {
        let directions = if lies_along_x {
            [HorizontalFacing::North, HorizontalFacing::South]
        } else {
            [HorizontalFacing::East, HorizontalFacing::West]
        };
        for &log_pos in context.logs {
            for facing in directions {
                let pos = log_pos.offset(facing.to_offset());
                if context.random.next_f32() <= PER_SIDE_PLACEMENT_CHANCE
                    && Self::is_replaceable_with_shelf_mushroom(context, pos)
                    && !Self::has_horizontally_adjacent_shelf_mushroom(context, pos)
                    && !Self::has_horizontally_adjacent_shelf_mushroom(context, log_pos)
                {
                    Self::place_mushroom(context, pos, facing);
                }
            }
        }
    }

    fn place_mushroom<T: GenerationCache>(
        context: &mut DecoratorContext<'_, T>,
        pos: BlockPos,
        facing: HorizontalFacing,
    ) {
        let mushroom = ShelfMushroomLikeProperties {
            age: context.random.next_bounded_i32(MAX_AGE_EXCLUSIVE) as u8,
            facing,
        };
        let state = BlockState::from_id(mushroom.to_state_id(&Block::SHELF_MUSHROOM));
        context.set_block(pos, state);
    }

    fn has_shelf_mushroom_at<T: GenerationCache>(
        context: &DecoratorContext<'_, T>,
        pos: BlockPos,
    ) -> bool {
        context.block_id(pos) == Block::SHELF_MUSHROOM
    }

    fn has_horizontally_adjacent_shelf_mushroom<T: GenerationCache>(
        context: &DecoratorContext<'_, T>,
        pos: BlockPos,
    ) -> bool {
        BlockDirection::horizontal()
            .iter()
            .any(|side| Self::has_shelf_mushroom_at(context, pos.offset(side.to_offset())))
    }

    fn is_replaceable_with_shelf_mushroom<T: GenerationCache>(
        context: &DecoratorContext<'_, T>,
        pos: BlockPos,
    ) -> bool {
        let is_water = |pos| context.block_id(pos) == Block::WATER;
        GenerationCache::get_block_state(context.level, &pos.0)
            .to_state()
            .replaceable()
            && !is_water(pos)
            && !BlockDirection::horizontal()
                .iter()
                .any(|side| is_water(pos.offset(side.to_offset())))
    }
}
