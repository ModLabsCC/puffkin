//! Vanilla `RenameNameplateToNameTagFix` (data version 4888).

use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};

use crate::{
    DataFixType, FixContext,
    fixes::util::{rename_id, visit_data_components, visit_entities},
};

const OLD_ATTR: &str = "minecraft:nameplate_distance";
const NEW_ATTR: &str = "minecraft:name_tag_distance";

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    rename(fix_type, nbt, OLD_ATTR, NEW_ATTR);
}

pub fn revert(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    rename(fix_type, nbt, NEW_ATTR, OLD_ATTR);
}

fn rename(fix_type: DataFixType, nbt: &mut NbtCompound, from: &str, to: &str) {
    visit_entities(fix_type, nbt, &mut |entity| {
        if let Some(NbtTag::List(attributes)) = entity.child_tags.get_mut("attributes") {
            for attr in attributes {
                if let NbtTag::Compound(c) = attr {
                    rename_id(c, "id", from, to);
                }
            }
        }
    });

    visit_data_components(fix_type, nbt, &mut |components| {
        if let Some(NbtTag::List(modifiers)) = components
            .child_tags
            .get_mut("minecraft:attribute_modifiers")
        {
            for modifier in modifiers {
                if let NbtTag::Compound(c) = modifier {
                    rename_id(c, "type", from, to);
                }
            }
        }
    });
}
