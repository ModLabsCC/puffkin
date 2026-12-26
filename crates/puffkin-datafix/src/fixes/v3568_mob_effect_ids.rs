//! Vanilla `MobEffectIdFix` (data version 3568).

use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};

use crate::{
    DataFixType, FixContext, ensure_namespaced,
    fixes::util::{
        Node, compound_mut, compounds_mut, has_namespaced_id, namespaced_id, rename_field, walk,
    },
};

/// Effects in the order of their numbers, which start at 1.
const EFFECTS: [&str; 33] = [
    "minecraft:speed",
    "minecraft:slowness",
    "minecraft:haste",
    "minecraft:mining_fatigue",
    "minecraft:strength",
    "minecraft:instant_health",
    "minecraft:instant_damage",
    "minecraft:jump_boost",
    "minecraft:nausea",
    "minecraft:regeneration",
    "minecraft:resistance",
    "minecraft:fire_resistance",
    "minecraft:water_breathing",
    "minecraft:invisibility",
    "minecraft:blindness",
    "minecraft:night_vision",
    "minecraft:hunger",
    "minecraft:weakness",
    "minecraft:poison",
    "minecraft:wither",
    "minecraft:health_boost",
    "minecraft:absorption",
    "minecraft:saturation",
    "minecraft:glowing",
    "minecraft:levitation",
    "minecraft:luck",
    "minecraft:unluck",
    "minecraft:slow_falling",
    "minecraft:conduit_power",
    "minecraft:dolphins_grace",
    "minecraft:bad_omen",
    "minecraft:hero_of_the_village",
    "minecraft:darkness",
];

const EFFECT_FIELDS: [(&str, &str); 5] = [
    ("Ambient", "ambient"),
    ("Amplifier", "amplifier"),
    ("Duration", "duration"),
    ("ShowParticles", "show_particles"),
    ("ShowIcon", "show_icon"),
];

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    walk(fix_type, nbt, &mut |node| match node {
        Node::BlockEntity(data) if has_namespaced_id(data, "minecraft:beacon") => {
            name_effect(data, "Primary", "primary_effect");
            name_effect(data, "Secondary", "secondary_effect");
        }
        Node::Entity(entity) => {
            match namespaced_id(entity).as_str() {
                "minecraft:mooshroom" => name_stew(entity),
                "minecraft:arrow" => {
                    name_effects(entity, "CustomPotionEffects", "custom_potion_effects");
                }
                "minecraft:area_effect_cloud" => name_effects(entity, "Effects", "effects"),
                _ => {}
            }
            name_effects(entity, "ActiveEffects", "active_effects");
        }
        Node::ItemStack(stack) => {
            let item = namespaced_id(stack);
            let Some(tag) = compound_mut(stack, "tag") else {
                return;
            };
            if item == "minecraft:suspicious_stew" {
                rename_field(tag, "Effects", "effects");
                for effect in compounds_mut(tag, "effects") {
                    name_effect(effect, "EffectId", "id");
                    rename_field(effect, "EffectDuration", "duration");
                }
            } else if holds_potion(&item) {
                name_effects(tag, "CustomPotionEffects", "custom_potion_effects");
            }
        }
        _ => {}
    });
}

pub fn revert(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    walk(fix_type, nbt, &mut |node| match node {
        Node::BlockEntity(data) if has_namespaced_id(data, "minecraft:beacon") => {
            number_effect(data, "primary_effect", "Primary");
            number_effect(data, "secondary_effect", "Secondary");
        }
        Node::Entity(entity) => {
            match namespaced_id(entity).as_str() {
                "minecraft:mooshroom" => number_stew(entity),
                "minecraft:arrow" => {
                    number_effects(entity, "custom_potion_effects", "CustomPotionEffects");
                }
                "minecraft:area_effect_cloud" => number_effects(entity, "effects", "Effects"),
                _ => {}
            }
            number_effects(entity, "active_effects", "ActiveEffects");
        }
        Node::ItemStack(stack) => {
            let item = namespaced_id(stack);
            let Some(tag) = compound_mut(stack, "tag") else {
                return;
            };
            if item == "minecraft:suspicious_stew" {
                rename_field(tag, "effects", "Effects");
                for effect in compounds_mut(tag, "Effects") {
                    number_effect(effect, "id", "EffectId");
                    rename_field(effect, "duration", "EffectDuration");
                }
            } else if holds_potion(&item) {
                number_effects(tag, "custom_potion_effects", "CustomPotionEffects");
            }
        }
        _ => {}
    });
}

pub fn holds_potion(item: &str) -> bool {
    matches!(
        item,
        "minecraft:potion"
            | "minecraft:splash_potion"
            | "minecraft:lingering_potion"
            | "minecraft:tipped_arrow"
    )
}

/// Removes effects without a name, like vanilla.
fn name_effect(nbt: &mut NbtCompound, from: &str, to: &str) {
    let number = nbt.get_numeric_int(from);
    nbt.child_tags.remove(from);
    if let Some(name) = number
        .and_then(|number| usize::try_from(number - 1).ok())
        .and_then(|index| EFFECTS.get(index))
    {
        nbt.put_string(to, (*name).to_string());
    }
}

fn number_effect(nbt: &mut NbtCompound, from: &str, to: &str) {
    let Some(NbtTag::String(name)) = nbt.child_tags.remove(from) else {
        return;
    };
    let name = ensure_namespaced(&name);
    if let Some(index) = EFFECTS.iter().position(|effect| *effect == name) {
        nbt.put_int(to, index as i32 + 1);
    }
}

fn name_effects(nbt: &mut NbtCompound, from: &str, to: &str) {
    rename_field(nbt, from, to);
    for effect in compounds_mut(nbt, to) {
        name_instance(effect);
    }
}

fn name_instance(effect: &mut NbtCompound) {
    name_effect(effect, "Id", "id");
    for (from, to) in EFFECT_FIELDS {
        rename_field(effect, from, to);
    }
    rename_field(effect, "HiddenEffect", "hidden_effect");
    if let Some(hidden) = compound_mut(effect, "hidden_effect") {
        name_instance(hidden);
    }
}

fn number_effects(nbt: &mut NbtCompound, from: &str, to: &str) {
    rename_field(nbt, from, to);
    for effect in compounds_mut(nbt, to) {
        number_instance(effect);
    }
}

fn number_instance(effect: &mut NbtCompound) {
    number_effect(effect, "id", "Id");
    for (to, from) in EFFECT_FIELDS {
        rename_field(effect, from, to);
    }
    rename_field(effect, "hidden_effect", "HiddenEffect");
    if let Some(hidden) = compound_mut(effect, "HiddenEffect") {
        number_instance(hidden);
    }
}

fn name_stew(mooshroom: &mut NbtCompound) {
    if mooshroom.has("EffectId") || mooshroom.has("EffectDuration") {
        let mut effect = NbtCompound::new();
        for key in ["EffectId", "EffectDuration"] {
            if let Some(value) = mooshroom.child_tags.remove(key) {
                effect.put(key, value);
            }
        }
        name_effect(&mut effect, "EffectId", "id");
        rename_field(&mut effect, "EffectDuration", "duration");
        if !effect.is_empty() {
            mooshroom.put_list("stew_effects", vec![NbtTag::Compound(effect)]);
        }
    }
}

fn number_stew(mooshroom: &mut NbtCompound) {
    let Some(NbtTag::List(effects)) = mooshroom.child_tags.remove("stew_effects") else {
        return;
    };
    if let Some(NbtTag::Compound(mut effect)) = effects.into_iter().next() {
        number_effect(&mut effect, "id", "EffectId");
        rename_field(&mut effect, "duration", "EffectDuration");
        mooshroom.child_tags.extend(effect.child_tags);
    }
}
