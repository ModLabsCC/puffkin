//! Vanilla `LegacyBlockRenameFix` and `ItemRenameFix` for grass (data version 3692).

use puffkin_nbt::compound::NbtCompound;

use crate::{
    DataFixType, FixContext,
    fixes::util::{rename_block, rename_item},
};

const OLD: &str = "minecraft:grass";
const NEW: &str = "minecraft:short_grass";

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    rename_block(fix_type, nbt, OLD, NEW);
    rename_item(fix_type, nbt, OLD, NEW);
}

pub fn revert(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    rename_block(fix_type, nbt, NEW, OLD);
    rename_item(fix_type, nbt, NEW, OLD);
}
