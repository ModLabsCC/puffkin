//! Vanilla `EntitySpawnerItemVariantComponentFix` (data version 4299).

use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};

use super::v3818_banner_patterns::{dye_name, dye_number};
use crate::{
    DataFixType, FixContext,
    fixes::util::{compound_mut, has_namespaced_id, namespaced_id, string_tag, visit_item_stacks},
};

const BUCKET_DATA: &str = "minecraft:bucket_entity_data";
const ENTITY_DATA: &str = "minecraft:entity_data";
const FISH_PATTERN: &str = "minecraft:tropical_fish/pattern";
const FISH_BASE_COLOR: &str = "minecraft:tropical_fish/base_color";
const FISH_PATTERN_COLOR: &str = "minecraft:tropical_fish/pattern_color";
const AXOLOTL_VARIANT: &str = "minecraft:axolotl/variant";
const SALMON_SIZE: &str = "minecraft:salmon/size";
const PAINTING: &str = "minecraft:painting";
const PAINTING_VARIANT: &str = "minecraft:painting/variant";

const FISH_PATTERNS: [(&str, i32); 12] = [
    ("kob", 0),
    ("flopper", 1),
    ("sunstreak", 256),
    ("stripey", 257),
    ("snooper", 512),
    ("glitter", 513),
    ("dasher", 768),
    ("blockfish", 769),
    ("brinely", 1024),
    ("betty", 1025),
    ("spotty", 1280),
    ("clayfish", 1281),
];
const AXOLOTL_VARIANTS: [&str; 5] = ["lucy", "wild", "gold", "cyan", "blue"];

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_item_stacks(fix_type, nbt, &mut |stack| {
        let item = namespaced_id(stack);
        let Some(components) = compound_mut(stack, "components") else {
            return;
        };
        let mut take = |key| {
            compound_mut(components, BUCKET_DATA)?
                .child_tags
                .remove(key)
        };
        match item.as_str() {
            "minecraft:tropical_fish_bucket" => {
                if let Some(variant) = take("BucketVariantTag").and_then(|tag| tag.as_numeric_int())
                {
                    let pattern = FISH_PATTERNS
                        .iter()
                        .find(|(_, number)| *number == variant & 0xFFFF)
                        .unwrap_or(&FISH_PATTERNS[0]);
                    let color = |shift: i32| string_tag(dye_name(variant >> shift & 0xFF));
                    components.put(FISH_PATTERN, string_tag(pattern.0));
                    components.put(FISH_BASE_COLOR, color(16));
                    components.put(FISH_PATTERN_COLOR, color(24));
                }
            }
            "minecraft:axolotl_bucket" => {
                if let Some(variant) = take("Variant").and_then(|tag| tag.as_numeric_int()) {
                    let variant = usize::try_from(variant)
                        .ok()
                        .and_then(|variant| AXOLOTL_VARIANTS.get(variant))
                        .unwrap_or(&AXOLOTL_VARIANTS[0]);
                    components.put(AXOLOTL_VARIANT, string_tag(variant));
                }
            }
            "minecraft:salmon_bucket" => {
                if let Some(size) = take("type") {
                    components.put(SALMON_SIZE, size);
                }
            }
            PAINTING => {
                if let Some(entity) = compound_mut(components, ENTITY_DATA)
                    && has_namespaced_id(entity, PAINTING)
                {
                    let variant = entity.child_tags.remove("variant");
                    if entity.child_tags.len() == 1 {
                        components.child_tags.remove(ENTITY_DATA);
                    }
                    if let Some(variant) = variant {
                        components.put(PAINTING_VARIANT, variant);
                    }
                }
            }
            _ => {}
        }
    });
}

pub fn revert(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_item_stacks(fix_type, nbt, &mut |stack| {
        let item = namespaced_id(stack);
        let Some(components) = compound_mut(stack, "components") else {
            return;
        };
        let (key, value) = match item.as_str() {
            "minecraft:tropical_fish_bucket" => {
                let mut take = |key| components.child_tags.remove(key);
                let pattern = take(FISH_PATTERN);
                let colors = [take(FISH_BASE_COLOR), take(FISH_PATTERN_COLOR)];
                if pattern.is_none() && colors.iter().all(Option::is_none) {
                    return;
                }
                let pattern = pattern.as_ref().and_then(NbtTag::extract_string);
                let pattern = FISH_PATTERNS
                    .iter()
                    .find(|(name, _)| Some(*name) == pattern)
                    .map_or(0, |(_, number)| *number);
                let [base, top] = colors.map(|color| {
                    let color = color.as_ref().and_then(NbtTag::extract_string);
                    color.map_or(0, dye_number)
                });
                let variant = pattern | base << 16 | top << 24;
                ("BucketVariantTag", NbtTag::Int(variant))
            }
            "minecraft:axolotl_bucket" => {
                let Some(variant) = components.child_tags.remove(AXOLOTL_VARIANT) else {
                    return;
                };
                let variant = AXOLOTL_VARIANTS
                    .iter()
                    .position(|name| Some(*name) == variant.extract_string());
                ("Variant", NbtTag::Int(variant.unwrap_or(0) as i32))
            }
            "minecraft:salmon_bucket" => {
                let Some(size) = components.child_tags.remove(SALMON_SIZE) else {
                    return;
                };
                ("type", size)
            }
            PAINTING => {
                if !components.has(PAINTING_VARIANT) {
                    return;
                }
                if !components.has(ENTITY_DATA) {
                    let mut entity = NbtCompound::new();
                    entity.put("id", string_tag(PAINTING));
                    components.put_compound(ENTITY_DATA, entity);
                }
                let variant = components.child_tags.remove(PAINTING_VARIANT);
                if let Some(entity) = compound_mut(components, ENTITY_DATA)
                    && let Some(variant) = variant
                {
                    entity.put("variant", variant);
                }
                return;
            }
            _ => return,
        };
        if !components.has(BUCKET_DATA) {
            components.put_compound(BUCKET_DATA, NbtCompound::new());
        }
        if let Some(data) = compound_mut(components, BUCKET_DATA) {
            data.put(key, value);
        }
    });
}
