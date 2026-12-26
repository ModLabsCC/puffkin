//! Vanilla `BlockPosFormatAndRenamesFix` (data version 3813), without the frames of maps.

use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};

use crate::{
    DataFixType, FixContext,
    fixes::util::{Node, compound_mut, has_namespaced_id, namespaced_id, rename_and_fix, walk},
};

/// The positions of an entity with their old and new names.
fn entity_positions(entity: &NbtCompound) -> &'static [(&'static str, &'static str)] {
    match namespaced_id(entity).as_str() {
        "minecraft:bee" => &[("HivePos", "hive_pos"), ("FlowerPos", "flower_pos")],
        "minecraft:end_crystal" => &[("BeamTarget", "beam_target")],
        "minecraft:wandering_trader" => &[("WanderTarget", "wander_target")],
        "minecraft:witch"
        | "minecraft:ravager"
        | "minecraft:pillager"
        | "minecraft:illusioner"
        | "minecraft:evoker"
        | "minecraft:vindicator" => &[("PatrolTarget", "patrol_target")],
        _ => &[],
    }
}

fn block_entity_positions(data: &NbtCompound) -> &'static [(&'static str, &'static str)] {
    match namespaced_id(data).as_str() {
        "minecraft:beehive" => &[("FlowerPos", "flower_pos")],
        "minecraft:end_gateway" => &[("ExitPortal", "exit_portal")],
        _ => &[],
    }
}

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    walk(fix_type, nbt, &mut |node| match node {
        Node::Entity(entity) => {
            for (old, new) in entity_positions(entity) {
                rename_and_fix(entity, old, new, to_array);
            }
            rename_and_fix(entity, "Leash", "leash", to_array);
        }
        Node::BlockEntity(data) => {
            for (old, new) in block_entity_positions(data) {
                rename_and_fix(data, old, new, to_array);
            }
        }
        Node::ItemStack(stack) => fix_compass(stack, to_array),
        _ => {}
    });
}

pub fn revert(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    walk(fix_type, nbt, &mut |node| match node {
        Node::Entity(entity) => {
            for (old, new) in entity_positions(entity) {
                rename_and_fix(entity, new, old, to_compound);
            }
            rename_and_fix(entity, "leash", "Leash", to_compound);
        }
        Node::BlockEntity(data) => {
            for (old, new) in block_entity_positions(data) {
                rename_and_fix(data, new, old, to_compound);
            }
        }
        Node::ItemStack(stack) => fix_compass(stack, to_compound),
        _ => {}
    });
}

fn fix_compass(stack: &mut NbtCompound, fix: fn(NbtTag) -> NbtTag) {
    if has_namespaced_id(stack, "minecraft:compass")
        && let Some(tag) = compound_mut(stack, "tag")
    {
        rename_and_fix(tag, "LodestonePos", "LodestonePos", fix);
    }
}

/// Vanilla `ExtraDataFixUtils.fixBlockPos`.
fn to_array(position: NbtTag) -> NbtTag {
    let NbtTag::Compound(compound) = &position else {
        return position;
    };
    match ["X", "Y", "Z"].map(|axis| compound.get_numeric_int(axis)) {
        [Some(x), Some(y), Some(z)] => NbtTag::IntArray(vec![x, y, z]),
        _ => position,
    }
}

fn to_compound(position: NbtTag) -> NbtTag {
    let NbtTag::IntArray(array) = &position else {
        return position;
    };
    let mut compound = NbtCompound::new();
    for (axis, value) in ["X", "Y", "Z"].iter().zip(array.iter()) {
        compound.put_int(axis, *value);
    }
    NbtTag::Compound(compound)
}
