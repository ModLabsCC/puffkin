//! Vanilla `TippedArrowPotionToItemFix` (data version 3818.2).

use puffkin_nbt::compound::NbtCompound;

use crate::{
    DataFixType, FixContext,
    fixes::util::{compound_mut, visit_entity},
};

const ARROW: &str = "minecraft:arrow";
/// Names on the entity and in the tag of its item.
const FIELDS: [(&str, &str); 3] = [
    ("Potion", "Potion"),
    ("custom_potion_effects", "custom_potion_effects"),
    ("Color", "CustomPotionColor"),
];

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_entity(fix_type, nbt, ARROW, &mut |arrow| {
        let mut moved = NbtCompound::new();
        for (old, new) in FIELDS {
            if let Some(value) = arrow.child_tags.remove(old) {
                moved.put(new, value);
            }
        }
        if moved.is_empty() {
            return;
        }
        if let Some(item) = compound_mut(arrow, "item") {
            let mut tag = item.get_compound("tag").cloned().unwrap_or_default();
            tag.child_tags.extend(moved.child_tags);
            item.put_compound("tag", tag);
        }
    });
}

pub fn revert(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_entity(fix_type, nbt, ARROW, &mut |arrow| {
        let Some(tag) = compound_mut(arrow, "item").and_then(|item| compound_mut(item, "tag"))
        else {
            return;
        };
        let moved = FIELDS.map(|(old, new)| (old, tag.child_tags.remove(new)));
        for (key, value) in moved {
            if let Some(value) = value {
                arrow.put(key, value);
            }
        }
    });
}
