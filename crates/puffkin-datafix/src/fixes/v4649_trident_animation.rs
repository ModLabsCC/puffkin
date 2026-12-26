//! Vanilla `TridentAnimationFix` (data version 4649).

use puffkin_nbt::compound::NbtCompound;

use crate::{
    DataFixType, FixContext,
    fixes::util::{compound_mut, string_tag, visit_data_components},
};

const OLD: &str = "spear";
const NEW: &str = "trident";

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    rename(fix_type, nbt, OLD, NEW);
}

pub fn revert(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    rename(fix_type, nbt, NEW, OLD);
}

fn rename(fix_type: DataFixType, nbt: &mut NbtCompound, from: &str, to: &str) {
    visit_data_components(fix_type, nbt, &mut |components| {
        if let Some(consumable) = compound_mut(components, "minecraft:consumable")
            && consumable.get_string("animation") == Some(from)
        {
            consumable.put("animation", string_tag(to));
        }
    });
}
