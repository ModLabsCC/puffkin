//! Vanilla `EntityAttributeBaseValueFix` for the follow range (data version 4187).

use puffkin_nbt::compound::NbtCompound;

use crate::{
    DataFixType, FixContext, ensure_namespaced,
    fixes::util::{compounds_mut, namespaced_id, visit_entities},
};

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_entities(fix_type, nbt, &mut |entity| {
        let (old, new) = match namespaced_id(entity).as_str() {
            "minecraft:villager" | "minecraft:bee" | "minecraft:allay" => (48.0, 16.0),
            "minecraft:llama" => (40.0, 16.0),
            "minecraft:piglin_brute" => (16.0, 12.0),
            "minecraft:warden" => (16.0, 24.0),
            _ => return,
        };
        for attribute in compounds_mut(entity, "attributes") {
            let is_range = attribute
                .get_string("id")
                .is_some_and(|id| ensure_namespaced(id) == "minecraft:follow_range");
            if is_range {
                let base = attribute.get_numeric_double("base").unwrap_or(0.0);
                attribute.put_double("base", if base == old { new } else { base });
            }
        }
    });
}
