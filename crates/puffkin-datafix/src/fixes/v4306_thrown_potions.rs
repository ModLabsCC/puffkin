//! Vanilla `ThrownPotionSplitFix` (data version 4306).

use puffkin_nbt::compound::NbtCompound;

use crate::{
    DataFixType, FixContext,
    fixes::util::{has_namespaced_id, visit_entities, visit_entity},
};

const POTION: &str = "minecraft:potion";
const SPLASH_POTION: &str = "minecraft:splash_potion";
const LINGERING_POTION: &str = "minecraft:lingering_potion";

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_entity(fix_type, nbt, POTION, &mut |potion| {
        let is_lingering = potion
            .get_compound("Item")
            .is_some_and(|item| has_namespaced_id(item, LINGERING_POTION));
        let id = if is_lingering {
            LINGERING_POTION
        } else {
            SPLASH_POTION
        };
        potion.put_string("id", id.to_string());
    });
}

pub fn revert(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_entities(fix_type, nbt, &mut |entity| {
        if has_namespaced_id(entity, SPLASH_POTION) || has_namespaced_id(entity, LINGERING_POTION) {
            entity.put_string("id", POTION.to_string());
        }
    });
}
