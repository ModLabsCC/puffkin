use std::collections::HashSet;

use puffkin_data::BlockDirection;
use puffkin_util::{math::position::BlockPos, random::RandomImpl};

use super::DecoratorContext;
use crate::generation::{block_state_provider::BlockStateProvider, proto_chunk::GenerationCache};

#[derive(Debug)]
pub struct AttachedToLeavesTreeDecorator {
    pub probability: f32,
    pub exclusion_radius_xz: i32,
    pub exclusion_radius_y: i32,
    pub block_provider: BlockStateProvider,
    pub required_empty_blocks: i32,
    pub directions: Vec<BlockDirection>,
}

impl AttachedToLeavesTreeDecorator {
    pub fn place<T: GenerationCache>(&self, context: &mut DecoratorContext<'_, T>) {
        let mut blacklist = HashSet::new();
        let mut leaves = context.leaves.to_vec();
        context.random.shuffle(&mut leaves);

        for leaf_pos in leaves {
            let direction = context
                .random
                .next_bounded_i32(self.directions.len() as i32);
            let direction = self.directions[direction as usize];
            let placement_pos = leaf_pos.offset(direction.to_offset());
            if blacklist.contains(&placement_pos)
                || context.random.next_f32() >= self.probability
                || !self.has_required_empty_blocks(context, leaf_pos, direction)
            {
                continue;
            }

            let (xz, y) = (self.exclusion_radius_xz, self.exclusion_radius_y);
            blacklist.extend(BlockPos::iterate(
                placement_pos.add(-xz, -y, -xz),
                placement_pos.add(xz, y, xz),
            ));
            context.place_from(placement_pos, &self.block_provider);
        }
    }

    fn has_required_empty_blocks<T: GenerationCache>(
        &self,
        context: &DecoratorContext<'_, T>,
        leaf_pos: BlockPos,
        direction: BlockDirection,
    ) -> bool {
        (1..=self.required_empty_blocks)
            .all(|i| context.is_air(leaf_pos.offset(direction.to_offset() * i)))
    }
}
