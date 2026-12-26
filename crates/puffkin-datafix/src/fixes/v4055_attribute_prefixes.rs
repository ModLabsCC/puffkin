//! Vanilla `AttributeIdPrefixFix` (data version 4055).

use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};

use crate::{
    DataFixType, FixContext, ensure_namespaced,
    fixes::util::{Node, compound_mut, compounds_mut, walk},
};

const PREFIXES: [&str; 4] = ["generic.", "horse.", "player.", "zombie."];

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    rename(fix_type, nbt, |id| {
        PREFIXES
            .iter()
            .find_map(|prefix| id.strip_prefix(prefix))
            .map(str::to_string)
    });
}

pub fn revert(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    rename(fix_type, nbt, |id| {
        let prefix = match id {
            "block_break_speed"
            | "block_interaction_range"
            | "entity_interaction_range"
            | "mining_efficiency"
            | "sneaking_speed"
            | "submerged_mining_speed"
            | "sweeping_damage_ratio" => "player.",
            "spawn_reinforcements" => "zombie.",
            _ => "generic.",
        };
        Some(format!("{prefix}{id}"))
    });
}

/// Renames attributes, whose ids are passed without the namespace.
fn rename(fix_type: DataFixType, nbt: &mut NbtCompound, name: impl Fn(&str) -> Option<String>) {
    let rename = |nbt: &mut NbtCompound, key| {
        if let Some(NbtTag::String(id)) = nbt.child_tags.get_mut(key)
            && let Some(new) = ensure_namespaced(id)
                .strip_prefix("minecraft:")
                .and_then(&name)
        {
            *id = format!("minecraft:{new}").into();
        }
    };
    walk(fix_type, nbt, &mut |node| match node {
        Node::Entity(entity) => {
            for attribute in compounds_mut(entity, "attributes") {
                rename(attribute, "id");
            }
        }
        Node::Components(components) => {
            if let Some(modifiers) = compound_mut(components, "minecraft:attribute_modifiers") {
                for modifier in compounds_mut(modifiers, "modifiers") {
                    rename(modifier, "type");
                }
            }
        }
        _ => {}
    });
}
