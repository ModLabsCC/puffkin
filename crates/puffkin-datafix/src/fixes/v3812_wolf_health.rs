//! Vanilla `FixWolfHealth` (data version 3812).

use puffkin_nbt::compound::NbtCompound;

use crate::{
    DataFixType, FixContext, ensure_namespaced,
    fixes::util::{compounds_mut, visit_entity},
};

const OLD_HEALTH: f64 = 20.0;
const NEW_HEALTH: f64 = 40.0;

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_entity(fix_type, nbt, "minecraft:wolf", &mut |wolf| {
        let mut adjusted = false;
        for attribute in compounds_mut(wolf, "Attributes") {
            let is_health = attribute
                .get_string("Name")
                .is_some_and(|name| ensure_namespaced(name) == "minecraft:generic.max_health");
            if is_health && attribute.get_numeric_double("Base") == Some(OLD_HEALTH) {
                attribute.put_double("Base", NEW_HEALTH);
                adjusted = true;
            }
        }
        if adjusted && let Some(health) = wolf.get_numeric_float("Health") {
            wolf.put_float("Health", health * 2.0);
        }
    });
}
