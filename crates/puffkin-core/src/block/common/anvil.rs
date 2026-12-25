//! Anvil rules that falling blocks and players share with the block.

use puffkin_data::block_properties::WallTorchLikeProperties;
use puffkin_data::{Block, BlockStateId};

#[must_use]
pub fn damage(state_id: BlockStateId) -> Option<BlockStateId> {
    let block = Block::from_state_id(state_id);
    let next_block = if block == &Block::ANVIL {
        &Block::CHIPPED_ANVIL
    } else if block == &Block::CHIPPED_ANVIL {
        &Block::DAMAGED_ANVIL
    } else {
        return None;
    };
    let props = WallTorchLikeProperties::from_state_id(state_id);
    Some(props.to_state_id(next_block))
}
