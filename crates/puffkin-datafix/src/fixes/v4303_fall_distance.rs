//! Vanilla `EntityFallDistanceFloatToDoubleFix` (data version 4303).

use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};

use crate::{
    DataFixType, FixContext,
    fixes::util::{rename_and_fix, visit_entities},
};

const OLD: &str = "FallDistance";
const NEW: &str = "fall_distance";

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_entities(fix_type, nbt, &mut |entity| {
        rename_and_fix(entity, OLD, NEW, |distance| {
            NbtTag::Double(distance.as_numeric_float().unwrap_or(0.0).into())
        });
    });
}

pub fn revert(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_entities(fix_type, nbt, &mut |entity| {
        rename_and_fix(entity, NEW, OLD, |distance| {
            NbtTag::Float(distance.as_numeric_float().unwrap_or(0.0))
        });
    });
}
