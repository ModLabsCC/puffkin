//! Vanilla `NamedEntityConvertUncheckedFix` for area effect clouds (data version 4420), which gives
//! the particle the name in the new schema.

use puffkin_nbt::compound::NbtCompound;

use super::v3818_area_effect_cloud_potion::AREA_EFFECT_CLOUD;
use crate::{
    DataFixType, FixContext,
    fixes::util::{rename_field, visit_entity},
};

const OLD: &str = "Particle";
const NEW: &str = "custom_particle";

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_entity(fix_type, nbt, AREA_EFFECT_CLOUD, &mut |cloud| {
        rename_field(cloud, OLD, NEW);
    });
}

pub fn revert(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_entity(fix_type, nbt, AREA_EFFECT_CLOUD, &mut |cloud| {
        rename_field(cloud, NEW, OLD);
    });
}
