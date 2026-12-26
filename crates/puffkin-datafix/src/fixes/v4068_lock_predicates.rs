//! Vanilla `LockComponentPredicateFix` and `ContainerBlockEntityLockPredicateFix` (data version
//! 4068).

use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};

use crate::{
    DataFixType, FixContext,
    fixes::util::{Node, walk},
};

const COMPONENT: &str = "minecraft:lock";
const CUSTOM_NAME: &str = "minecraft:custom_name";

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    walk(fix_type, nbt, &mut |node| match node {
        Node::Components(components) => fix(components, COMPONENT, COMPONENT, &to_predicate),
        Node::BlockEntity(data) => fix(data, "Lock", "lock", &to_predicate),
        _ => {}
    });
}

pub fn revert(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    walk(fix_type, nbt, &mut |node| match node {
        Node::Components(components) => fix(components, COMPONENT, COMPONENT, &to_name),
        Node::BlockEntity(data) => fix(data, "lock", "Lock", &to_name),
        _ => {}
    });
}

/// Removes locks that `convert` has no result for.
fn fix(nbt: &mut NbtCompound, from: &str, to: &str, convert: &dyn Fn(&NbtTag) -> Option<NbtTag>) {
    if let Some(lock) = nbt.child_tags.remove(from)
        && let Some(lock) = convert(&lock)
    {
        nbt.put(to, lock);
    }
}

fn to_predicate(lock: &NbtTag) -> Option<NbtTag> {
    let name = lock.extract_string().filter(|name| !name.is_empty())?;
    let name = name.replace('\\', "\\\\").replace('"', "\\\"");
    let mut components = NbtCompound::new();
    components.put_string(CUSTOM_NAME, format!("\"{name}\""));
    let mut predicate = NbtCompound::new();
    predicate.put_compound("components", components);
    Some(NbtTag::Compound(predicate))
}

/// The name of the key, `None` for locks that ask for something else.
fn to_name(lock: &NbtTag) -> Option<NbtTag> {
    let name = lock
        .extract_compound()?
        .get_compound("components")?
        .get_string(CUSTOM_NAME)?;
    let name = serde_json::from_str(name).unwrap_or_else(|_| name.to_string());
    Some(NbtTag::String(name.into()))
}
