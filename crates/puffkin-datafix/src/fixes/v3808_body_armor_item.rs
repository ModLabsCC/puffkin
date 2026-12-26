//! Vanilla `HorseBodyArmorItemFix` (data versions 3808 to 3808.2).

use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};

use crate::{
    DataFixType, FixContext,
    fixes::util::{namespaced_id, rename_field, visit_entities},
};

const DEFAULT_DROP_CHANCE: f32 = 0.085;
const GUARANTEED_DROP_CHANCE: f32 = 2.0;
/// The chest in `ArmorItems`, which also held the armor of horses.
const CHEST: usize = 2;

fn old_key(entity: &NbtCompound) -> Option<&'static str> {
    match namespaced_id(entity).as_str() {
        "minecraft:horse" => Some("ArmorItem"),
        "minecraft:llama" | "minecraft:trader_llama" => Some("DecorItem"),
        _ => None,
    }
}

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_entities(fix_type, nbt, &mut |entity| {
        let Some(key) = old_key(entity) else { return };
        let Some(armor) = entity.child_tags.remove(key) else {
            return;
        };
        if key == "ArmorItem" {
            for (list, empty) in [
                ("ArmorItems", NbtTag::Compound(NbtCompound::new())),
                ("ArmorDropChances", NbtTag::Float(DEFAULT_DROP_CHANCE)),
            ] {
                if let Some(NbtTag::List(entries)) = entity.child_tags.get_mut(list)
                    && let Some(chest) = entries.get_mut(CHEST)
                {
                    *chest = empty;
                }
            }
        }
        entity.put("body_armor_item", armor);
        entity.put_float("body_armor_drop_chance", GUARANTEED_DROP_CHANCE);
    });
}

pub fn revert(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_entities(fix_type, nbt, &mut |entity| {
        if let Some(key) = old_key(entity) {
            rename_field(entity, "body_armor_item", key);
            entity.child_tags.remove("body_armor_drop_chance");
        }
    });
}
