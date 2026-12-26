//! Vanilla `ItemStackCustomNameToOverrideComponentFix`,
//! `BannerEntityCustomNameToOverrideComponentFix` and `TrialSpawnerConfigFix` (data version 3825).

use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};

use crate::{
    DataFixType, FixContext,
    fixes::util::{
        compound_mut, namespaced_id, rename_field, visit_block_entity, visit_item_stacks,
    },
    text::translation_key,
};

pub const OMINOUS_BANNER: &str = "block.minecraft.ominous_banner";
const BANNER: &str = "minecraft:banner";
const CUSTOM_NAME: &str = "minecraft:custom_name";
const ITEM_NAME: &str = "minecraft:item_name";

const MAP_NAMES: [&str; 11] = [
    "filled_map.buried_treasure",
    "filled_map.explorer_jungle",
    "filled_map.explorer_swamp",
    "filled_map.mansion",
    "filled_map.monument",
    "filled_map.trial_chambers",
    "filled_map.village_desert",
    "filled_map.village_plains",
    "filled_map.village_savanna",
    "filled_map.village_snowy",
    "filled_map.village_taiga",
];

const SPAWNER_CONFIG: [&str; 9] = [
    "spawn_range",
    "total_mobs",
    "simultaneous_mobs",
    "total_mobs_added_per_player",
    "simultaneous_mobs_added_per_player",
    "ticks_between_spawn",
    "spawn_potentials",
    "loot_tables_to_eject",
    "items_to_drop_when_ominous",
];

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    rename_item_names(fix_type, nbt, CUSTOM_NAME, ITEM_NAME);
    visit_block_entity(fix_type, nbt, BANNER, &mut |banner| {
        if is_ominous(banner.get("CustomName"))
            && let Some(name) = banner.child_tags.remove("CustomName")
        {
            let mut components = NbtCompound::new();
            components.put(ITEM_NAME, name);
            components.put_compound("minecraft:hide_additional_tooltip", NbtCompound::new());
            banner.put_compound("components", components);
        }
    });
    visit_block_entity(fix_type, nbt, "minecraft:trial_spawner", &mut |spawner| {
        let mut config = NbtCompound::new();
        for key in SPAWNER_CONFIG {
            if let Some(value) = spawner.child_tags.remove(key) {
                config.put(key, value);
            }
        }
        if !config.is_empty() {
            spawner.put_compound("normal_config", config);
        }
    });
}

pub fn revert(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    rename_item_names(fix_type, nbt, ITEM_NAME, CUSTOM_NAME);
    visit_block_entity(fix_type, nbt, BANNER, &mut |banner| {
        if let Some(components) = compound_mut(banner, "components")
            && is_ominous(components.get(ITEM_NAME))
            && let Some(name) = components.child_tags.remove(ITEM_NAME)
        {
            banner.put("CustomName", name);
        }
    });
}

fn rename_item_names(fix_type: DataFixType, nbt: &mut NbtCompound, from: &str, to: &str) {
    visit_item_stacks(fix_type, nbt, &mut |stack| {
        let is_expected: fn(&str) -> bool = match namespaced_id(stack).as_str() {
            "minecraft:white_banner" => |key| key == OMINOUS_BANNER,
            "minecraft:filled_map" => |key| MAP_NAMES.contains(&key),
            _ => return,
        };
        if let Some(components) = compound_mut(stack, "components")
            && components
                .get_string(from)
                .and_then(translation_key)
                .is_some_and(|key| is_expected(&key))
        {
            rename_field(components, from, to);
        }
    });
}

pub fn is_ominous(name: Option<&NbtTag>) -> bool {
    name.and_then(NbtTag::extract_string)
        .and_then(translation_key)
        .is_some_and(|key| key == OMINOUS_BANNER)
}
