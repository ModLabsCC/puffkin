//! Vanilla `ChestedHorsesInventoryZeroIndexingFix` (data version 3809).

use puffkin_nbt::compound::NbtCompound;

use crate::{
    DataFixType, FixContext,
    fixes::util::{compounds_mut, namespaced_id, visit_entities},
};

/// Slots of the saddle and the armor, which came first.
const EQUIPMENT_SLOTS: i32 = 2;

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    move_slots(fix_type, nbt, -EQUIPMENT_SLOTS);
}

pub fn revert(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    move_slots(fix_type, nbt, EQUIPMENT_SLOTS);
}

fn move_slots(fix_type: DataFixType, nbt: &mut NbtCompound, by: i32) {
    visit_entities(fix_type, nbt, &mut |entity| {
        if matches!(
            namespaced_id(entity).as_str(),
            "minecraft:llama" | "minecraft:trader_llama" | "minecraft:mule" | "minecraft:donkey"
        ) {
            for stack in compounds_mut(entity, "Items") {
                if let Some(slot) = stack.get_numeric_int("Slot") {
                    stack.put_byte("Slot", (slot + by) as i8);
                }
            }
        }
    });
}
