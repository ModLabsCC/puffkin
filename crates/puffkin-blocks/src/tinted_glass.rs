use puffkin_macros::puffkin_block;

use puffkin_core::block::BlockBehaviour;

#[puffkin_block("minecraft:tinted_glass")]
pub struct TintedGlassBlock;

impl BlockBehaviour for TintedGlassBlock {}
