//! Vanilla `AreaEffectCloudPotionFix` (data version 3818.6).

use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};

use crate::{DataFixType, FixContext, fixes::util::visit_entity};

pub const AREA_EFFECT_CLOUD: &str = "minecraft:area_effect_cloud";
const FIELDS: [(&str, &str); 3] = [
    ("Color", "custom_color"),
    ("effects", "custom_effects"),
    ("Potion", "potion"),
];

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_entity(fix_type, nbt, AREA_EFFECT_CLOUD, &mut |cloud| {
        let mut contents = NbtCompound::new();
        for (old, new) in FIELDS {
            if let Some(value) = cloud.child_tags.remove(old) {
                contents.put(new, value);
            }
        }
        if !contents.is_empty() {
            cloud.put_compound("potion_contents", contents);
        }
    });
}

pub fn revert(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_entity(fix_type, nbt, AREA_EFFECT_CLOUD, &mut |cloud| {
        let Some(NbtTag::Compound(mut contents)) = cloud.child_tags.remove("potion_contents")
        else {
            return;
        };
        for (old, new) in FIELDS {
            if let Some(value) = contents.child_tags.remove(new) {
                cloud.put(old, value);
            }
        }
    });
}
