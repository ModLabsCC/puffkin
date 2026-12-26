//! Vanilla `BoatSplitFix` (data version 4067).

use puffkin_nbt::compound::NbtCompound;

use crate::{
    DataFixType, FixContext,
    fixes::util::{namespaced_id, visit_entities},
};

const WOODS: [&str; 8] = [
    "oak", "spruce", "birch", "jungle", "acacia", "cherry", "dark_oak", "mangrove",
];

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_entities(fix_type, nbt, &mut |entity| {
        let chest = match namespaced_id(entity).as_str() {
            "minecraft:boat" => "",
            "minecraft:chest_boat" => "chest_",
            _ => return,
        };
        let id = match entity.get_string("Type").unwrap_or_default() {
            "bamboo" => format!("minecraft:bamboo_{chest}raft"),
            wood if WOODS.contains(&wood) => format!("minecraft:{wood}_{chest}boat"),
            _ => format!("minecraft:oak_{chest}boat"),
        };
        entity.child_tags.remove("Type");
        entity.put_string("id", id);
    });
}

pub fn revert(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_entities(fix_type, nbt, &mut |entity| {
        let id = namespaced_id(entity);
        let Some(name) = id
            .strip_prefix("minecraft:")
            .and_then(|name| name.strip_suffix("_boat").or(name.strip_suffix("_raft")))
        else {
            return;
        };
        let (wood, id) = name
            .strip_suffix("_chest")
            .map_or((name, "minecraft:boat"), |wood| {
                (wood, "minecraft:chest_boat")
            });
        entity.put_string("Type", wood.to_string());
        entity.put_string("id", id.to_string());
    });
}
