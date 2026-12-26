//! Vanilla `ExplorerMapItemFix` and `RemoveDataComponentFix("minecraft:map_color")` (v5008).

use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};

use crate::{
    DataFixType, FixContext, ensure_namespaced,
    fixes::util::{
        compound_mut, get_plain_translation_key, namespaced_id, visit_data_components,
        visit_item_stacks,
    },
};

/// Type of decoration, item and the name the item had before.
const MAPS: [(&str, &str, &str); 11] = [
    ("mansion", "woodland_explorer_map", "mansion"),
    ("monument", "ocean_explorer_map", "monument"),
    ("trial_chambers", "trial_explorer_map", "trial_chambers"),
    ("jungle_temple", "jungle_explorer_map", "explorer_jungle"),
    ("swamp_hut", "swamp_explorer_map", "explorer_swamp"),
    ("village_desert", "desert_village_map", "village_desert"),
    ("village_plains", "plains_village_map", "village_plains"),
    ("village_savanna", "savanna_village_map", "village_savanna"),
    ("village_snowy", "snowy_village_map", "village_snowy"),
    ("village_taiga", "taiga_village_map", "village_taiga"),
    ("red_x", "buried_treasure_map", "buried_treasure"),
];
const FILLED_MAP: &str = "minecraft:filled_map";

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_item_stacks(fix_type, nbt, &mut fix_explorer_map);
    visit_data_components(fix_type, nbt, &mut |components| {
        components.child_tags.remove("minecraft:map_color");
        components.child_tags.remove("!minecraft:map_color");
    });
}

pub fn revert(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_item_stacks(fix_type, nbt, &mut |item| {
        let id = namespaced_id(item);
        let Some((.., legacy_name)) = MAPS
            .iter()
            .find(|(_, map, _)| id.strip_prefix("minecraft:") == Some(map))
        else {
            return;
        };
        item.put_string("id", FILLED_MAP.to_string());
        if !item.has("components") {
            item.put_compound("components", NbtCompound::new());
        }
        if let Some(components) = compound_mut(item, "components")
            && !components.has("minecraft:item_name")
        {
            let mut name = NbtCompound::new();
            name.put_string("translate", format!("filled_map.{legacy_name}"));
            components.put_compound("minecraft:item_name", name);
        }
    });
}

fn fix_explorer_map(item: &mut NbtCompound) {
    let is_filled_map = item
        .get_string("id")
        .is_some_and(|id| ensure_namespaced(id) == FILLED_MAP);
    if !is_filled_map {
        return;
    }

    let Some((_, new_item, legacy_name)) = item
        .get_compound("components")
        .and_then(|c| c.get_compound("minecraft:map_decorations"))
        .and_then(|d| d.get_compound("+"))
        .and_then(|plus| plus.get_string("type"))
        .and_then(|decoration| {
            let decoration = decoration.strip_prefix("minecraft:").unwrap_or(decoration);
            MAPS.iter().find(|(known, ..)| *known == decoration)
        })
    else {
        return;
    };

    item.put_string("id", format!("minecraft:{new_item}"));
    if let Some(NbtTag::Compound(components)) = item.child_tags.get_mut("components")
        && components
            .get("minecraft:item_name")
            .and_then(get_plain_translation_key)
            .is_some_and(|key| key.strip_prefix("filled_map.") == Some(legacy_name))
    {
        components.child_tags.remove("minecraft:item_name");
    }
}
