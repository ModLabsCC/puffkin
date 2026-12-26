//! Vanilla `BlockStateFieldNamesFix` (data version 5006).

use puffkin_nbt::compound::NbtCompound;

use crate::{
    DataFixType, FixContext,
    fixes::util::{Node, rename_field, walk},
};

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    walk(fix_type, nbt, &mut |node| {
        if let Node::BlockState(state) = node {
            rename_field(state, "Name", "id");
            rename_field(state, "Properties", "properties");
        }
    });
}

pub fn revert(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    walk(fix_type, nbt, &mut |node| {
        if let Node::BlockState(state) = node {
            rename_field(state, "id", "Name");
            rename_field(state, "properties", "Properties");
        }
    });
}
