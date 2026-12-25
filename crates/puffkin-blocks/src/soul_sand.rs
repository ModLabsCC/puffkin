use puffkin_macros::puffkin_block;

use puffkin_core::block::{BlockBehaviour, PathComputationType};

#[puffkin_block("minecraft:soul_sand")]
pub struct SoulSandBlock;

impl BlockBehaviour for SoulSandBlock {
    fn is_pathfindable(
        &self,
        _state: &puffkin_data::BlockState,
        _computation_type: PathComputationType,
    ) -> bool {
        false
    }
}
