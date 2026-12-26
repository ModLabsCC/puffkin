//! Vanilla `LegacyBlockPropertyRenameAndFix` for creaking hearts (data version 4294).

use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};

use crate::{
    DataFixType, FixContext, ensure_namespaced,
    fixes::util::{Node, compound_mut, rename_and_fix, string_tag, walk},
};

const OLD: &str = "active";
const NEW: &str = "creaking_heart_state";

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_properties(fix_type, nbt, &mut |properties| {
        rename_and_fix(properties, OLD, NEW, |active| {
            string_tag(match active.extract_string() {
                Some("true") => "awake",
                _ => "uprooted",
            })
        });
    });
}

pub fn revert(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_properties(fix_type, nbt, &mut |properties| {
        rename_and_fix(properties, NEW, OLD, |state| {
            string_tag(match state.extract_string() {
                Some("uprooted") => "false",
                _ => "true",
            })
        });
    });
}

fn visit_properties(
    fix_type: DataFixType,
    nbt: &mut NbtCompound,
    f: &mut dyn FnMut(&mut NbtCompound),
) {
    walk(fix_type, nbt, &mut |node| {
        if let Node::BlockState(state) = node
            && let Some(NbtTag::String(name)) = state.get("Name")
            && ensure_namespaced(name) == "minecraft:creaking_heart"
            && let Some(properties) = compound_mut(state, "Properties")
        {
            f(properties);
        }
    });
}
