//! Vanilla `InlineBlockPosFormatFix` (data version 4314). The fields that only players have are
//! left out, because worlds are only upgraded from Minecraft 1.21.11 on.

use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};

use crate::{
    DataFixType, FixContext,
    fixes::util::{namespaced_id, rename_field, visit_entities},
};

const SLEEPING: ([&str; 3], &str) = (["SleepingX", "SleepingY", "SleepingZ"], "sleeping_pos");
const TRAVEL_POS: [&str; 3] = ["TravelPosX", "TravelPosY", "TravelPosZ"];

/// The position of an entity and the field that got another name with it.
struct Fields {
    old: [&'static str; 3],
    new: &'static str,
    renamed: Option<(&'static str, &'static str)>,
}

fn fields(id: &str) -> Option<Fields> {
    let (old, new, renamed) = match id {
        "minecraft:vex" => (
            ["BoundX", "BoundY", "BoundZ"],
            "bound_pos",
            Some(("LifeTicks", "life_ticks")),
        ),
        "minecraft:phantom" => (["AX", "AY", "AZ"], "anchor_pos", Some(("Size", "size"))),
        "minecraft:turtle" => (
            ["HomePosX", "HomePosY", "HomePosZ"],
            "home_pos",
            Some(("HasEgg", "has_egg")),
        ),
        "minecraft:item_frame"
        | "minecraft:glow_item_frame"
        | "minecraft:painting"
        | "minecraft:leash_knot" => (["TileX", "TileY", "TileZ"], "block_pos", None),
        _ => return None,
    };
    Some(Fields { old, new, renamed })
}

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_entities(fix_type, nbt, &mut |entity| {
        join(entity, SLEEPING.0, SLEEPING.1);
        let id = namespaced_id(entity);
        if let Some(fields) = fields(&id) {
            join(entity, fields.old, fields.new);
            if let Some((old, new)) = fields.renamed {
                rename_field(entity, old, new);
            }
        }
        if id == "minecraft:turtle" {
            for key in TRAVEL_POS {
                entity.child_tags.remove(key);
            }
        }
    });
}

pub fn revert(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_entities(fix_type, nbt, &mut |entity| {
        split(entity, SLEEPING.1, SLEEPING.0);
        if let Some(fields) = fields(&namespaced_id(entity)) {
            split(entity, fields.new, fields.old);
            if let Some((old, new)) = fields.renamed {
                rename_field(entity, new, old);
            }
        }
    });
}

/// Vanilla `ExtraDataFixUtils.fixInlineBlockPos`.
fn join(nbt: &mut NbtCompound, from: [&str; 3], to: &str) {
    if let [Some(x), Some(y), Some(z)] = from.map(|key| nbt.get_numeric_int(key)) {
        for key in from {
            nbt.child_tags.remove(key);
        }
        nbt.put(to, NbtTag::IntArray(vec![x, y, z]));
    }
}

fn split(nbt: &mut NbtCompound, from: &str, to: [&str; 3]) {
    if let Some(NbtTag::IntArray(position)) = nbt.child_tags.remove(from) {
        for (key, value) in to.into_iter().zip(position) {
            nbt.put_int(key, value);
        }
    }
}
