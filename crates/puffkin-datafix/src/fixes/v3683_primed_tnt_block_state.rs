//! Vanilla `PrimedTntBlockStateFixer` (data version 3683).

use puffkin_nbt::compound::NbtCompound;

use crate::{
    DataFixType, FixContext,
    fixes::util::{rename_field, visit_entity},
};

const TNT: &str = "minecraft:tnt";

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_entity(fix_type, nbt, TNT, &mut |entity| {
        let mut state = NbtCompound::new();
        state.put_string("Name", TNT.to_string());
        entity.put_compound("block_state", state);
        if let Some(fuse) = entity.get("Fuse").cloned() {
            entity.put("fuse", fuse);
        }
    });
}

pub fn revert(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_entity(fix_type, nbt, TNT, &mut |entity| {
        entity.child_tags.remove("block_state");
        rename_field(entity, "fuse", "Fuse");
    });
}
