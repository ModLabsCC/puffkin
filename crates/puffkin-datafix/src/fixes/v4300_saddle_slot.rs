//! Vanilla `SaddleEquipmentSlotFix` (data version 4300).

use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};

use crate::{
    DataFixType, FixContext,
    fixes::util::{compound_mut, namespaced_id, visit_entities},
};

const SADDLE_ITEM: &str = "SaddleItem";
const SADDLE_FLAG: &str = "Saddle";
const NEW_SADDLE: &str = "saddle";
const DROP_CHANCES: &str = "drop_chances";
const GUARANTEED_DROP: f32 = 2.0;

fn has_saddle_item(id: &str) -> bool {
    matches!(
        id,
        "minecraft:horse"
            | "minecraft:skeleton_horse"
            | "minecraft:zombie_horse"
            | "minecraft:donkey"
            | "minecraft:mule"
            | "minecraft:camel"
            | "minecraft:llama"
            | "minecraft:trader_llama"
    )
}

fn has_saddle_flag(id: &str) -> bool {
    matches!(id, "minecraft:pig" | "minecraft:strider")
}

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_entities(fix_type, nbt, &mut |entity| {
        let id = namespaced_id(entity);
        let saddle = if has_saddle_item(&id) {
            entity.child_tags.remove(SADDLE_ITEM)
        } else if has_saddle_flag(&id) {
            let flag = entity.child_tags.remove(SADDLE_FLAG);
            let is_saddled = flag
                .and_then(|flag| flag.as_numeric_int())
                .is_some_and(|flag| flag != 0);
            is_saddled.then(|| {
                let mut saddle = NbtCompound::new();
                saddle.put_string("id", "minecraft:saddle".to_string());
                saddle.put_int("count", 1);
                NbtTag::Compound(saddle)
            })
        } else {
            None
        };
        if let Some(saddle) = saddle {
            entity.put(NEW_SADDLE, saddle);
            let mut chances = match entity.child_tags.remove(DROP_CHANCES) {
                Some(NbtTag::Compound(chances)) => chances,
                _ => NbtCompound::new(),
            };
            chances.put_float(NEW_SADDLE, GUARANTEED_DROP);
            entity.put_compound(DROP_CHANCES, chances);
        }
    });
}

pub fn revert(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_entities(fix_type, nbt, &mut |entity| {
        let id = namespaced_id(entity);
        let Some(saddle) = entity.child_tags.remove(NEW_SADDLE) else {
            return;
        };
        if has_saddle_item(&id) {
            entity.put(SADDLE_ITEM, saddle);
        } else if has_saddle_flag(&id) {
            entity.put_bool(SADDLE_FLAG, true);
        }
        if let Some(chances) = compound_mut(entity, DROP_CHANCES) {
            chances.child_tags.remove(NEW_SADDLE);
            if chances.is_empty() {
                entity.child_tags.remove(DROP_CHANCES);
            }
        }
    });
}
