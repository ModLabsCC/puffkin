//! Vanilla `AttributesRenameLegacy` for the jump strength (data version 3814).

use puffkin_nbt::compound::NbtCompound;

use crate::{
    DataFixType, FixContext,
    fixes::util::{Node, compound_mut, compounds_mut, rename_id, walk},
};

const OLD: &str = "minecraft:horse.jump_strength";
const NEW: &str = "minecraft:generic.jump_strength";

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    rename(fix_type, nbt, OLD, NEW);
}

pub fn revert(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    rename(fix_type, nbt, NEW, OLD);
}

fn rename(fix_type: DataFixType, nbt: &mut NbtCompound, from: &str, to: &str) {
    walk(fix_type, nbt, &mut |node| match node {
        Node::Entity(entity) => {
            for attribute in compounds_mut(entity, "Attributes") {
                rename_id(attribute, "Name", from, to);
            }
        }
        Node::ItemStack(stack) => {
            if let Some(tag) = compound_mut(stack, "tag") {
                for modifier in compounds_mut(tag, "AttributeModifiers") {
                    rename_id(modifier, "AttributeName", from, to);
                }
            }
        }
        _ => {}
    });
}
