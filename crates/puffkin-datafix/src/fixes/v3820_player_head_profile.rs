//! Vanilla `PlayerHeadBlockProfileFix` (data version 3820).

use puffkin_nbt::compound::NbtCompound;

use super::{
    util::visit_block_entity,
    v3818_item_components::{fix_profile, revert_profile},
};
use crate::{DataFixType, FixContext};

const SKULL: &str = "minecraft:skull";

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_block_entity(fix_type, nbt, SKULL, &mut |skull| {
        let owner = skull.child_tags.remove("SkullOwner");
        let extra = skull.child_tags.remove("ExtraType");
        if let Some(owner) = owner.or(extra) {
            skull.put_compound("profile", fix_profile(&owner));
        }
    });
}

pub fn revert(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_block_entity(fix_type, nbt, SKULL, &mut |skull| {
        if let Some(profile) = skull.child_tags.remove("profile") {
            skull.put_compound("SkullOwner", revert_profile(&profile));
        }
    });
}
