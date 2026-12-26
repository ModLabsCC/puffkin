//! Vanilla `EquipmentFormatFix` (data version 4301).

use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};

use crate::{DataFixType, FixContext, fixes::util::visit_entities};

const LISTS: [(&str, &[&str]); 2] = [
    ("ArmorItems", &["feet", "legs", "chest", "head"]),
    ("HandItems", &["mainhand", "offhand"]),
];
const ITEMS: [(&str, &str); 2] = [("body_armor_item", "body"), ("saddle", "saddle")];
const EQUIPMENT: &str = "equipment";

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_entities(fix_type, nbt, &mut |entity| {
        let mut equipment = NbtCompound::new();
        for (key, slots) in LISTS {
            if let Some(NbtTag::List(stacks)) = entity.child_tags.remove(key) {
                for (slot, stack) in slots.iter().zip(stacks) {
                    // Empty slots are empty compounds
                    if let NbtTag::Compound(stack) = stack
                        && stack.has("id")
                    {
                        equipment.put_compound(slot, stack);
                    }
                }
            }
        }
        for (key, slot) in ITEMS {
            if let Some(stack) = entity.child_tags.remove(key) {
                equipment.put(slot, stack);
            }
        }
        if !equipment.is_empty() {
            entity.put_compound(EQUIPMENT, equipment);
        }
    });
}

pub fn revert(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_entities(fix_type, nbt, &mut |entity| {
        let Some(NbtTag::Compound(mut equipment)) = entity.child_tags.remove(EQUIPMENT) else {
            return;
        };
        for (key, slots) in LISTS {
            if slots.iter().any(|slot| equipment.has(slot)) {
                let stacks = slots
                    .iter()
                    .map(|slot| equipment.child_tags.remove(*slot))
                    .map(|stack| stack.unwrap_or_else(|| NbtTag::Compound(NbtCompound::new())))
                    .collect();
                entity.put_list(key, stacks);
            }
        }
        for (key, slot) in ITEMS {
            if let Some(stack) = equipment.child_tags.remove(slot) {
                entity.put(key, stack);
            }
        }
    });
}
