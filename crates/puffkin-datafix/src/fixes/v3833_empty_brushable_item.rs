//! Vanilla `RemoveEmptyItemInBrushableBlockFix` (data version 3833).

use puffkin_nbt::compound::NbtCompound;

use super::{util::visit_block_entity, v3828_empty_trade_item::is_empty_stack};
use crate::{DataFixType, FixContext};

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_block_entity(fix_type, nbt, "minecraft:brushable_block", &mut |block| {
        if block.get_compound("item").is_some_and(is_empty_stack) {
            block.child_tags.remove("item");
        }
    });
}
