//! Vanilla `OminousBannerRarityFix` (data version 4054).

use puffkin_nbt::compound::NbtCompound;

use super::{
    util::{Node, compound_mut, has_namespaced_id, walk},
    v3825_item_names::{OMINOUS_BANNER, is_ominous},
};
use crate::{DataFixType, FixContext};

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    walk(fix_type, nbt, &mut |node| match node {
        Node::BlockEntity(data) if has_namespaced_id(data, "minecraft:banner") => fix(data),
        Node::ItemStack(stack) if has_namespaced_id(stack, "minecraft:white_banner") => fix(stack),
        _ => {}
    });
}

fn fix(banner: &mut NbtCompound) {
    if let Some(components) = compound_mut(banner, "components")
        && is_ominous(components.get("minecraft:item_name"))
    {
        let name = serde_json::json!({ "translate": OMINOUS_BANNER });
        components.put_string("minecraft:item_name", name.to_string());
        components.put_string("minecraft:rarity", "uncommon".to_string());
    }
}
