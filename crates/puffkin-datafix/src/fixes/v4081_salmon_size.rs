//! Vanilla `EntitySalmonSizeFix` (data version 4081).

use puffkin_nbt::compound::NbtCompound;

use crate::{DataFixType, FixContext, fixes::util::visit_entity};

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_entity(fix_type, nbt, "minecraft:salmon", &mut |salmon| {
        if salmon.get_string("type") != Some("large") {
            salmon.put_string("type", "medium".to_string());
        }
    });
}
