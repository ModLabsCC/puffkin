//! Vanilla `FoodToConsumableFix` (data version 4059).

use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};

use crate::{
    DataFixType, FixContext,
    fixes::util::{compound_mut, compounds_mut, rename_field, visit_data_components},
};

const FOOD: &str = "minecraft:food";
const CONSUMABLE: &str = "minecraft:consumable";
const APPLY_EFFECTS: &str = "minecraft:apply_effects";
const DEFAULT_SECONDS: f32 = 1.6;

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_data_components(fix_type, nbt, &mut |components| {
        let Some(food) = compound_mut(components, FOOD) else {
            return;
        };
        let seconds = food
            .get_numeric_float("eat_seconds")
            .unwrap_or(DEFAULT_SECONDS);
        food.child_tags.remove("eat_seconds");
        let effects: Vec<_> = compounds_mut(food, "effects")
            .map(|old| {
                let effect = old.child_tags.remove("effect");
                let mut effects = NbtCompound::new();
                effects.put_string("type", APPLY_EFFECTS.to_string());
                effects.put_list("effects", effect.into_iter().collect());
                effects.put_float(
                    "probability",
                    old.get_numeric_float("probability").unwrap_or(1.0),
                );
                NbtTag::Compound(effects)
            })
            .collect();
        food.child_tags.remove("effects");
        let remainder = food.child_tags.remove("using_converts_to");

        if let Some(remainder) = remainder {
            components.put("minecraft:use_remainder", remainder);
        }
        let mut consumable = NbtCompound::new();
        consumable.put_float("consume_seconds", seconds);
        consumable.put_list("on_consume_effects", effects);
        components.put_compound(CONSUMABLE, consumable);
    });
}

pub fn revert(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_data_components(fix_type, nbt, &mut |components| {
        if components.get_compound(FOOD).is_none() {
            return;
        }
        let consumable = components.child_tags.remove(CONSUMABLE);
        rename_field(components, "minecraft:use_remainder", "using_converts_to");
        let remainder = components.child_tags.remove("using_converts_to");
        let Some(food) = compound_mut(components, FOOD) else {
            return;
        };
        if let Some(remainder) = remainder {
            food.put("using_converts_to", remainder);
        }
        let Some(NbtTag::Compound(consumable)) = consumable else {
            return;
        };
        food.put_float(
            "eat_seconds",
            consumable
                .get_numeric_float("consume_seconds")
                .unwrap_or(DEFAULT_SECONDS),
        );
        let effects = consumable
            .get_list("on_consume_effects")
            .unwrap_or_default();
        let effects = effects
            .iter()
            .filter_map(NbtTag::extract_compound)
            .filter(|effect| effect.get_string("type") == Some(APPLY_EFFECTS))
            .flat_map(|effect| {
                let probability = effect.get_numeric_float("probability").unwrap_or(1.0);
                let effects = effect.get_list("effects").unwrap_or_default();
                effects.iter().map(move |effect| {
                    let mut old = NbtCompound::new();
                    old.put("effect", effect.clone());
                    old.put_float("probability", probability);
                    NbtTag::Compound(old)
                })
            })
            .collect();
        food.put_list("effects", effects);
    });
}
