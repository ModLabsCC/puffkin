//! Vanilla `InvalidBlockEntityLockFix` and `InvalidLockComponentFix` (data version 4176).

use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};

use crate::{
    DataFixType, FixContext,
    fixes::util::{Node, walk},
};

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    walk(fix_type, nbt, &mut |node| {
        let (nbt, key) = match node {
            Node::BlockEntity(data) => (data, "lock"),
            Node::Components(components) => (components, "minecraft:lock"),
            _ => return,
        };
        if nbt.get(key).is_some_and(is_broken) {
            nbt.child_tags.remove(key);
        }
    });
}

/// Whether the lock only asks for a key with an empty name.
fn is_broken(lock: &NbtTag) -> bool {
    let only = |nbt: &NbtTag, key| {
        let nbt = nbt
            .extract_compound()
            .filter(|nbt| nbt.child_tags.len() == 1)?;
        nbt.get(key).cloned()
    };
    only(lock, "components")
        .and_then(|components| only(&components, "minecraft:custom_name"))
        .is_some_and(|name| name.extract_string() == Some("\"\""))
}
