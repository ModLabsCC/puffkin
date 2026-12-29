use puffkin_data::BlockDirection;
use puffkin_data::block_properties::Axis;
use puffkin_util::math::int_provider::IntProvider;
use puffkin_util::math::position::BlockPos;
use puffkin_util::random::{RandomGenerator, RandomImpl};

use super::{FoliageAttachment, GrowingTree};
use crate::generation::proto_chunk::GenerationCache;

#[derive(Debug)]
pub struct PoplarTrunkPlacer {
    pub trunk_height_above_branches: IntProvider,
    pub branch_amount: IntProvider,
}

impl PoplarTrunkPlacer {
    pub fn place_trunk<T: GenerationCache>(
        &self,
        tree: &mut GrowingTree<'_, T>,
        height: i32,
        origin: BlockPos,
    ) -> Vec<FoliageAttachment> {
        tree.place_below_trunk_block(origin.down());
        let branch_height = height - self.trunk_height_above_branches.get(tree.random);

        for y in 0..height {
            let pos = origin.up_height(y);
            tree.place_log(pos);
            // The directions are shuffled on every layer, branching or not.
            let directions = Self::shuffled_directions(tree.random);
            if branch_height - 1 == y {
                let branches = self.branch_amount.get(tree.random).max(0) as usize;
                for direction in directions.into_iter().take(branches) {
                    tree.place_log_along(pos.offset(direction.to_offset()), direction.to_axis());
                }
            }
        }
        vec![FoliageAttachment::new(
            origin.up_height(branch_height),
            0,
            false,
        )]
    }

    // Vanilla shuffles all six and drops the vertical ones after
    fn shuffled_directions(random: &mut RandomGenerator) -> Vec<BlockDirection> {
        let mut directions = [
            BlockDirection::Down,
            BlockDirection::Up,
            BlockDirection::North,
            BlockDirection::South,
            BlockDirection::West,
            BlockDirection::East,
        ];
        random.shuffle(&mut directions);
        directions
            .into_iter()
            .filter(|direction| direction.to_axis() != Axis::Y)
            .collect()
    }
}
