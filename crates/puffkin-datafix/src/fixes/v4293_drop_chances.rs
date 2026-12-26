//! Vanilla `DropChancesFormatFix` (data version 4293).

use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};

use crate::{DataFixType, FixContext, fixes::util::visit_entities};

const ARMOR_SLOT_NAMES: [&str; 4] = ["feet", "legs", "chest", "head"];
const HAND_SLOT_NAMES: [&str; 2] = ["mainhand", "offhand"];
const DEFAULT_CHANCE: f32 = 0.085;

const LISTS: [(&str, &[&str]); 2] = [
    ("ArmorDropChances", &ARMOR_SLOT_NAMES),
    ("HandDropChances", &HAND_SLOT_NAMES),
];
const BODY_CHANCE: &str = "body_armor_drop_chance";

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_entities(fix_type, nbt, &mut |entity| {
        let mut chances = NbtCompound::new();
        let mut add = |slot: &str, chance: &NbtTag| {
            if let Some(chance) = chance.as_numeric_float()
                && chance != DEFAULT_CHANCE
            {
                chances.put_float(slot, chance);
            }
        };
        for (key, slots) in LISTS {
            if let Some(NbtTag::List(list)) = entity.child_tags.remove(key) {
                for (slot, chance) in slots.iter().zip(&list) {
                    add(slot, chance);
                }
            }
        }
        if let Some(chance) = entity.child_tags.remove(BODY_CHANCE) {
            add("body", &chance);
        }
        if !chances.is_empty() {
            entity.put_compound("drop_chances", chances);
        }
    });
}

pub fn revert(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_entities(fix_type, nbt, &mut |entity| {
        let Some(NbtTag::Compound(chances)) = entity.child_tags.remove("drop_chances") else {
            return;
        };
        for (key, slots) in LISTS {
            if slots.iter().any(|slot| chances.has(slot)) {
                let list = slots
                    .iter()
                    .map(|slot| chances.get_numeric_float(slot).unwrap_or(DEFAULT_CHANCE))
                    .map(NbtTag::Float)
                    .collect();
                entity.put_list(key, list);
            }
        }
        if let Some(chance) = chances.get_numeric_float("body") {
            entity.put_float(BODY_CHANCE, chance);
        }
    });
}
