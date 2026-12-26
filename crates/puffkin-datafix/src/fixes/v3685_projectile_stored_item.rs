//! Vanilla `FixProjectileStoredItem` (data version 3685).

use puffkin_nbt::compound::NbtCompound;

use crate::{
    DataFixType, FixContext,
    fixes::util::{namespaced_id, rename_field, visit_entities},
};

const TRIDENT: &str = "minecraft:trident";

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_entities(fix_type, nbt, &mut |entity| {
        let item = match namespaced_id(entity).as_str() {
            "minecraft:arrow" => match entity.get_string("Potion") {
                None | Some("minecraft:empty") => "minecraft:arrow",
                Some(_) => "minecraft:tipped_arrow",
            },
            "minecraft:spectral_arrow" => "minecraft:spectral_arrow",
            TRIDENT => {
                rename_field(entity, "Trident", "item");
                return;
            }
            _ => return,
        };
        let mut stack = NbtCompound::new();
        stack.put_string("id", item.to_string());
        stack.put_int("Count", 1);
        entity.put_compound("item", stack);
    });
}

pub fn revert(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_entities(
        fix_type,
        nbt,
        &mut |entity| match namespaced_id(entity).as_str() {
            "minecraft:arrow" | "minecraft:spectral_arrow" => {
                entity.child_tags.remove("item");
            }
            TRIDENT => rename_field(entity, "item", "Trident"),
            _ => {}
        },
    );
}
