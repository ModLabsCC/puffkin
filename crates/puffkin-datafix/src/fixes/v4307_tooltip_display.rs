//! Vanilla `TooltipDisplayComponentFix` (data version 4307).

use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};

use crate::{
    DataFixType, FixContext, ensure_namespaced,
    fixes::util::{string_tag, visit_data_components},
};

const TOOLTIP_DISPLAY: &str = "minecraft:tooltip_display";
const HIDE_TOOLTIP: &str = "minecraft:hide_tooltip";
const HIDE_ADDITIONAL_TOOLTIP: &str = "minecraft:hide_additional_tooltip";
const SHOW_IN_TOOLTIP: &str = "show_in_tooltip";

const CONVERTED_ADDITIONAL_TOOLTIP_TYPES: [&str; 17] = [
    "minecraft:banner_patterns",
    "minecraft:bees",
    "minecraft:block_entity_data",
    "minecraft:block_state",
    "minecraft:bundle_contents",
    "minecraft:charged_projectiles",
    "minecraft:container",
    "minecraft:container_loot",
    "minecraft:firework_explosion",
    "minecraft:fireworks",
    "minecraft:instrument",
    "minecraft:map_id",
    "minecraft:painting/variant",
    "minecraft:pot_decorations",
    "minecraft:potion_contents",
    "minecraft:tropical_fish/pattern",
    "minecraft:written_book_content",
];

/// Components that decided themselves whether they are shown, with the field that is left of them.
const COMPONENTS: [(&str, Option<&str>); 9] = [
    ("minecraft:can_place_on", Some(PREDICATES)),
    ("minecraft:can_break", Some(PREDICATES)),
    ("minecraft:trim", None),
    ("minecraft:unbreakable", None),
    ("minecraft:dyed_color", Some("rgb")),
    ("minecraft:attribute_modifiers", Some("modifiers")),
    ("minecraft:enchantments", Some("levels")),
    ("minecraft:stored_enchantments", Some("levels")),
    ("minecraft:jukebox_playable", Some("song")),
];
const PREDICATES: &str = "predicates";

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_data_components(fix_type, nbt, &mut |components| {
        let mut hidden = Vec::new();
        for (key, field) in COMPONENTS {
            let Some(NbtTag::Compound(component)) = components.child_tags.get_mut(key) else {
                continue;
            };
            if field == Some(PREDICATES) && !component.has(PREDICATES) {
                continue;
            }
            let shown = component.child_tags.remove(SHOW_IN_TOOLTIP);
            if shown.and_then(|shown| shown.as_numeric_int()) == Some(0) {
                hidden.push(key);
            }
            if let Some(value) = field.and_then(|field| component.child_tags.remove(field)) {
                components.put(key, value);
            }
        }
        let hide_tooltip = components.child_tags.remove(HIDE_TOOLTIP).is_some();
        if components
            .child_tags
            .remove(HIDE_ADDITIONAL_TOOLTIP)
            .is_some()
        {
            let types = CONVERTED_ADDITIONAL_TOOLTIP_TYPES.into_iter();
            hidden.extend(types.filter(|key| components.has(key)));
        }
        if hide_tooltip || !hidden.is_empty() {
            let mut display = NbtCompound::new();
            display.put_bool("hide_tooltip", hide_tooltip);
            display.put_list(
                "hidden_components",
                hidden.into_iter().map(string_tag).collect(),
            );
            components.put_compound(TOOLTIP_DISPLAY, display);
        }
    });
}

pub fn revert(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_data_components(fix_type, nbt, &mut |components| {
        let display = match components.child_tags.remove(TOOLTIP_DISPLAY) {
            Some(NbtTag::Compound(display)) => display,
            _ => NbtCompound::new(),
        };
        let is_hidden = |component: &str| {
            let hidden = display.get_list("hidden_components").unwrap_or_default();
            let mut hidden = hidden.iter().filter_map(NbtTag::extract_string);
            hidden.any(|key| ensure_namespaced(key) == component)
        };
        for (key, field) in COMPONENTS {
            let Some(value) = components.child_tags.remove(key) else {
                continue;
            };
            let mut component = match (field, value) {
                (Some(field), value) => {
                    let value = match value {
                        NbtTag::Compound(_) if field == PREDICATES => NbtTag::List(vec![value]),
                        value => value,
                    };
                    let mut component = NbtCompound::new();
                    component.put(field, value);
                    component
                }
                (None, NbtTag::Compound(component)) => component,
                (None, _) => continue,
            };
            if is_hidden(key) {
                component.put_bool(SHOW_IN_TOOLTIP, false);
            }
            components.put_compound(key, component);
        }
        if display.get_bool("hide_tooltip") == Some(true) {
            components.put_compound(HIDE_TOOLTIP, NbtCompound::new());
        }
        if CONVERTED_ADDITIONAL_TOOLTIP_TYPES
            .into_iter()
            .any(is_hidden)
        {
            components.put_compound(HIDE_ADDITIONAL_TOOLTIP, NbtCompound::new());
        }
    });
}
