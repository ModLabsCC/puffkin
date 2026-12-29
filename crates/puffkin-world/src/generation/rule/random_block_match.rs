use puffkin_data::{BlockId, BlockStateId};
use puffkin_util::random::{RandomGenerator, RandomImpl};

#[derive(Debug)]
pub struct RandomBlockMatchRuleTest {
    pub block: BlockId,
    pub probability: f32,
}

impl RandomBlockMatchRuleTest {
    pub fn test(&self, state: BlockStateId, random: &mut RandomGenerator) -> bool {
        self.block == state.to_block_id() && random.next_f32() < self.probability
    }
}

#[cfg(test)]
mod tests {
    use puffkin_data::Block;
    use puffkin_util::random::xoroshiro128::Xoroshiro;

    use super::*;

    #[test]
    fn every_state_of_the_block_matches() {
        let rule = RandomBlockMatchRuleTest {
            block: Block::STONE_BRICK_STAIRS.id,
            probability: 1.0,
        };
        let mut random = RandomGenerator::Xoroshiro(Xoroshiro::from_seed(0));
        for state in Block::STONE_BRICK_STAIRS.states {
            assert!(rule.test(state.id, &mut random));
        }
        assert!(!rule.test(Block::STONE.default_state.id, &mut random));
    }
}
