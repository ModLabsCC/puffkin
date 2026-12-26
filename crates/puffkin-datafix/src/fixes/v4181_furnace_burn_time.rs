//! Vanilla `BlockEntityFurnaceBurnTimeFix` (data version 4181).

use puffkin_nbt::compound::NbtCompound;

use crate::{
    DataFixType, FixContext,
    fixes::util::{namespaced_id, rename_field, visit_block_entities},
};

const FIELDS: [(&str, &str); 3] = [
    ("CookTime", "cooking_time_spent"),
    ("CookTimeTotal", "cooking_total_time"),
    ("BurnTime", "lit_time_remaining"),
];

fn is_furnace(data: &NbtCompound) -> bool {
    matches!(
        namespaced_id(data).as_str(),
        "minecraft:furnace" | "minecraft:smoker" | "minecraft:blast_furnace"
    )
}

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_block_entities(fix_type, nbt, &mut |furnace| {
        if is_furnace(furnace) {
            for (old, new) in FIELDS {
                rename_field(furnace, old, new);
            }
            if let Some(time) = furnace.get("lit_time_remaining").cloned() {
                furnace.put("lit_total_time", time);
            }
        }
    });
}

pub fn revert(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_block_entities(fix_type, nbt, &mut |furnace| {
        if is_furnace(furnace) {
            for (old, new) in FIELDS {
                rename_field(furnace, new, old);
            }
            furnace.child_tags.remove("lit_total_time");
        }
    });
}
