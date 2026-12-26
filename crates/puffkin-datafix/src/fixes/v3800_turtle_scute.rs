//! Vanilla `ItemRenameFix` for scutes (data version 3800).

use puffkin_nbt::compound::NbtCompound;

use crate::{DataFixType, FixContext, fixes::util::rename_item};

const OLD: &str = "minecraft:scute";
const NEW: &str = "minecraft:turtle_scute";

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    rename_item(fix_type, nbt, OLD, NEW);
}

pub fn revert(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    rename_item(fix_type, nbt, NEW, OLD);
}
