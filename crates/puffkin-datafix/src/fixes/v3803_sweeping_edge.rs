//! Vanilla `RenameEnchantmentsFix` for sweeping (data version 3803).

use puffkin_nbt::compound::NbtCompound;

use crate::{
    DataFixType, FixContext,
    fixes::util::{compound_mut, compounds_mut, rename_id, visit_item_stacks},
};

const OLD: &str = "minecraft:sweeping";
const NEW: &str = "minecraft:sweeping_edge";

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    rename(fix_type, nbt, OLD, NEW);
}

pub fn revert(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    rename(fix_type, nbt, NEW, OLD);
}

fn rename(fix_type: DataFixType, nbt: &mut NbtCompound, from: &str, to: &str) {
    visit_item_stacks(fix_type, nbt, &mut |stack| {
        if let Some(tag) = compound_mut(stack, "tag") {
            for key in ["Enchantments", "StoredEnchantments"] {
                for enchantment in compounds_mut(tag, key) {
                    rename_id(enchantment, "id", from, to);
                }
            }
        }
    });
}
