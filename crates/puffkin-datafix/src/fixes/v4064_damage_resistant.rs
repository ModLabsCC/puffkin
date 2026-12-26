//! Vanilla `FireResistantToDamageResistantComponentFix` (data version 4064).

use puffkin_nbt::compound::NbtCompound;

use crate::{
    DataFixType, FixContext,
    fixes::util::{rename_component, visit_data_components},
};

const FIRE_RESISTANT: &str = "minecraft:fire_resistant";
const DAMAGE_RESISTANT: &str = "minecraft:damage_resistant";
const FIRE: &str = "#minecraft:is_fire";

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_data_components(fix_type, nbt, &mut |components| {
        rename_component(components, FIRE_RESISTANT, DAMAGE_RESISTANT);
        if components.has(DAMAGE_RESISTANT) {
            let mut resistant = NbtCompound::new();
            resistant.put_string("types", FIRE.to_string());
            components.put_compound(DAMAGE_RESISTANT, resistant);
        }
    });
}

pub fn revert(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_data_components(fix_type, nbt, &mut |components| {
        let is_fire = components
            .get_compound(DAMAGE_RESISTANT)
            .is_some_and(|resistant| resistant.get_string("types") == Some(FIRE));
        if is_fire {
            components.child_tags.remove(DAMAGE_RESISTANT);
            components.put_compound(FIRE_RESISTANT, NbtCompound::new());
        }
    });
}
