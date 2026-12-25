//! What a wither and its skulls can destroy.

use puffkin_data::{
    Block,
    tag::{self, Taggable},
};

#[must_use]
pub fn can_destroy(block: &Block) -> bool {
    !block.is_air() && !block.has_tag(&tag::Block::MINECRAFT_WITHER_IMMUNE)
}
