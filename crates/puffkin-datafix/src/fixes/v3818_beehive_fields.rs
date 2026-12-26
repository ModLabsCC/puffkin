//! Vanilla `BeehiveFieldRenameFix` (data version 3818).

use puffkin_nbt::compound::NbtCompound;

use crate::{
    DataFixType, FixContext,
    fixes::util::{compounds_mut, rename_field, visit_block_entity},
};

const BEEHIVE: &str = "minecraft:beehive";
const FIELDS: [(&str, &str); 3] = [
    ("EntityData", "entity_data"),
    ("TicksInHive", "ticks_in_hive"),
    ("MinOccupationTicks", "min_ticks_in_hive"),
];

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_block_entity(fix_type, nbt, BEEHIVE, &mut |hive| {
        rename_field(hive, "Bees", "bees");
        for bee in compounds_mut(hive, "bees") {
            for (old, new) in FIELDS {
                rename_field(bee, old, new);
            }
        }
    });
}

pub fn revert(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_block_entity(fix_type, nbt, BEEHIVE, &mut |hive| {
        rename_field(hive, "bees", "Bees");
        for bee in compounds_mut(hive, "Bees") {
            for (old, new) in FIELDS {
                rename_field(bee, new, old);
            }
        }
    });
}
