//! Vanilla `ItemRenameFix` for explorer maps (data version 5012).

use puffkin_nbt::compound::NbtCompound;

use crate::{
    DataFixType, FixContext,
    fixes::util::{rename_id, visit_item_stacks},
};

const RENAMES: [(&str, &str); 5] = [
    (
        "minecraft:ocean_explorer_map",
        "minecraft:ocean_monument_map",
    ),
    ("minecraft:swamp_explorer_map", "minecraft:swamp_hut_map"),
    (
        "minecraft:trial_explorer_map",
        "minecraft:buried_trial_chambers_map",
    ),
    (
        "minecraft:woodland_explorer_map",
        "minecraft:woodland_mansion_map",
    ),
    (
        "minecraft:jungle_explorer_map",
        "minecraft:jungle_pyramid_map",
    ),
];

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_item_stacks(fix_type, nbt, &mut |item| {
        for (old, new) in RENAMES {
            rename_id(item, "id", old, new);
        }
    });
}

pub fn revert(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_item_stacks(fix_type, nbt, &mut |item| {
        for (old, new) in RENAMES {
            rename_id(item, "id", new, old);
        }
    });
}
