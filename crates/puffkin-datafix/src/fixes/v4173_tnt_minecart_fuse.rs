//! Vanilla `EntityFieldsRenameFix` for the fuse of TNT minecarts (data version 4173).

use puffkin_nbt::compound::NbtCompound;

use crate::{
    DataFixType, FixContext,
    fixes::util::{rename_field, visit_entity},
};

const TNT_MINECART: &str = "minecraft:tnt_minecart";

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_entity(fix_type, nbt, TNT_MINECART, &mut |minecart| {
        rename_field(minecart, "TNTFuse", "fuse");
    });
}

pub fn revert(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_entity(fix_type, nbt, TNT_MINECART, &mut |minecart| {
        rename_field(minecart, "fuse", "TNTFuse");
    });
}
