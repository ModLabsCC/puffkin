use puffkin_core::block::registry::BlockActionResult;
use puffkin_core::block::{BlockBehaviour, NormalUseArgs};

use puffkin_macros::puffkin_block;

#[puffkin_block("minecraft:fletching_table")]
pub struct FletchingTableBlock;

impl BlockBehaviour for FletchingTableBlock {
    fn normal_use(&self, _args: NormalUseArgs<'_>) -> BlockActionResult {
        BlockActionResult::Pass
    }
}
