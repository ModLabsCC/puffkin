use puffkin_macros::puffkin_block;

use puffkin_core::block::BlockBehaviour;

#[puffkin_block("minecraft:structure_void")]
pub struct StructureVoidBlock;

impl BlockBehaviour for StructureVoidBlock {}
