use super::dynamic_registry_loader::json_to_nbt_tag;
use puffkin_data::{
    data_component::DataComponent,
    data_component_impl::{ConsumeEffect, TrimImpl},
    item::Item,
    item_stack::{ItemStack, MAX_NBT_COUNT},
    recipes::RecipeCategoryTypes,
    tag::{RegistryKey, get_tag_ids},
    trim_pattern::TrimPattern,
};
use puffkin_nbt::tag::NbtTag;
use puffkin_protocol::codec::recipe::{
    DynamicRecipe, OwnedBrewingRecipe, OwnedCookingRecipe, OwnedCookingRecipeType,
    OwnedCraftingRecipe, OwnedRecipeIngredient, OwnedRecipeResult, OwnedSmithingTransformRecipe,
    OwnedSmithingTrimRecipe, OwnedSpecialCraftingRecipe, OwnedStonecutterRecipe,
};
use serde_json::Value;

fn recipe_type(value: &Value) -> Option<&str> {
    let raw_type = value.get("type")?.as_str()?;
    Some(raw_type.strip_prefix("minecraft:").unwrap_or(raw_type))
}

/// Whether recipes of this type only do a part of what vanilla's do, such as dyeing without
/// mixing colors. The game's own recipe with the same id does all of it.
pub(super) fn is_approximated(value: &Value) -> bool {
    recipe_type(value).is_some_and(|recipe_type| {
        matches!(
            recipe_type,
            "crafting_transmute" | "crafting_dye" | "crafting_decorated_pot" | "crafting_imbue"
        ) || recipe_type.starts_with("crafting_special_")
    })
}

pub(super) fn parse_recipe(namespace: &str, name: &str, value: &Value) -> Option<DynamicRecipe> {
    let recipe_id = format!("{namespace}:{name}");

    match recipe_type(value)? {
        "crafting_shaped" => parse_shaped(recipe_id, value).map(DynamicRecipe::Crafting),
        "crafting_shapeless" => parse_shapeless(recipe_id, value).map(DynamicRecipe::Crafting),
        "crafting_transmute" => parse_transmute(recipe_id, value).map(DynamicRecipe::Crafting),
        "crafting_dye" => parse_dye(recipe_id, value).map(DynamicRecipe::Crafting),
        "crafting_decorated_pot" => {
            parse_decorated_pot(recipe_id, value).map(DynamicRecipe::Crafting)
        }
        "crafting_imbue" => parse_imbue(recipe_id, value).map(DynamicRecipe::Crafting),
        "stonecutting" => parse_stonecutting(recipe_id, value).map(DynamicRecipe::Stonecutting),
        "smithing_transform" => {
            parse_smithing_transform(recipe_id, value).map(DynamicRecipe::SmithingTransform)
        }
        "smithing_trim" => parse_smithing_trim(recipe_id, value).map(DynamicRecipe::SmithingTrim),
        s if s.starts_with("crafting_special_") => {
            let category = parse_category(value.get("category"));
            Some(DynamicRecipe::SpecialCrafting(OwnedSpecialCraftingRecipe {
                recipe_id,
                category,
            }))
        }
        "smelting" => parse_cooking(recipe_id, value, 200)
            .map(|c| DynamicRecipe::Cooking(OwnedCookingRecipeType::Smelting(c))),
        "blasting" => parse_cooking(recipe_id, value, 100)
            .map(|c| DynamicRecipe::Cooking(OwnedCookingRecipeType::Blasting(c))),
        "smoking" => parse_cooking(recipe_id, value, 100)
            .map(|c| DynamicRecipe::Cooking(OwnedCookingRecipeType::Smoking(c))),
        "campfire_cooking" => parse_cooking(recipe_id, value, 600)
            .map(|c| DynamicRecipe::Cooking(OwnedCookingRecipeType::CampfireCooking(c))),
        "brewing" => parse_brewing(recipe_id, value).map(DynamicRecipe::Brewing),
        _ => None,
    }
}

fn normalize_id(id: &str) -> String {
    if id.contains(':') {
        id.to_string()
    } else {
        format!("minecraft:{id}")
    }
}

fn parse_ingredient(value: &Value) -> Option<OwnedRecipeIngredient> {
    match value {
        Value::String(s) => Some(s.strip_prefix('#').map_or_else(
            || OwnedRecipeIngredient::Simple(normalize_id(s)),
            |tag| OwnedRecipeIngredient::Tagged(normalize_id(tag)),
        )),
        Value::Object(map) => map
            .get("tag")
            .and_then(Value::as_str)
            .map(|tag| OwnedRecipeIngredient::Tagged(normalize_id(tag)))
            .or_else(|| {
                map.get("item")
                    .and_then(Value::as_str)
                    .map(|item| OwnedRecipeIngredient::Simple(normalize_id(item)))
            }),
        Value::Array(arr) => {
            let mut ids = Vec::new();
            for item in arr {
                if let Some(s) = item.as_str() {
                    ids.push(normalize_id(s));
                } else if let Some(obj_item) = item.get("item").and_then(Value::as_str) {
                    ids.push(normalize_id(obj_item));
                }
            }
            if ids.is_empty() {
                None
            } else {
                Some(OwnedRecipeIngredient::OneOf(ids))
            }
        }
        _ => None,
    }
}

fn parse_result(value: &Value) -> Option<OwnedRecipeResult> {
    match value {
        Value::String(s) => Some(OwnedRecipeResult {
            item_id: normalize_id(s),
            count: 1,
            stack: None,
        }),
        Value::Object(map) => {
            let id = map
                .get("id")
                .or_else(|| map.get("item"))
                .and_then(Value::as_str)?;
            let count = map
                .get("count")
                .and_then(Value::as_u64)
                .unwrap_or(1)
                .min(99) as u8;
            Some(OwnedRecipeResult {
                item_id: normalize_id(id),
                count,
                stack: map
                    .contains_key("components")
                    .then(|| parse_result_stack(value))
                    .flatten(),
            })
        }
        _ => None,
    }
}

fn parse_category(value: Option<&Value>) -> RecipeCategoryTypes {
    let Some(val) = value.and_then(Value::as_str) else {
        return RecipeCategoryTypes::Misc;
    };
    match val.to_ascii_lowercase().as_str() {
        "equipment" => RecipeCategoryTypes::Equipment,
        "building" => RecipeCategoryTypes::Building,
        "redstone" | "restone" => RecipeCategoryTypes::Restone,
        "food" => RecipeCategoryTypes::Food,
        "blocks" => RecipeCategoryTypes::Blocks,
        _ => RecipeCategoryTypes::Misc,
    }
}

/// Vanilla `ShapedRecipePattern.MAX_SIZE`.
const MAX_SIZE: usize = 3;

/// Vanilla `ShapedRecipePattern.shrink`. Returns `None` for patterns vanilla rejects: more than
/// three rows or columns, rows of different widths, or no ingredients.
#[must_use]
pub fn shrink(pattern: &[&str]) -> Option<Vec<String>> {
    if pattern.len() > MAX_SIZE {
        return None;
    }
    let rows: Vec<Vec<char>> = pattern.iter().map(|row| row.chars().collect()).collect();
    let width = rows.first()?.len();
    if width > MAX_SIZE || rows.iter().any(|row| row.len() != width) {
        return None;
    }

    let is_filled = |c: &char| *c != ' ';
    let top = rows.iter().position(|row| row.iter().any(is_filled))?;
    let bottom = rows.iter().rposition(|row| row.iter().any(is_filled))?;
    let left = rows
        .iter()
        .filter_map(|row| row.iter().position(is_filled))
        .min()?;
    let right = rows
        .iter()
        .filter_map(|row| row.iter().rposition(is_filled))
        .max()?;
    Some(
        rows[top..=bottom]
            .iter()
            .map(|row| row[left..=right].iter().collect())
            .collect(),
    )
}

fn parse_show_notification(value: &Value) -> bool {
    value
        .get("show_notification")
        .and_then(Value::as_bool)
        .unwrap_or(true)
}

fn parse_shaped(recipe_id: String, value: &Value) -> Option<OwnedCraftingRecipe> {
    let pattern = value
        .get("pattern")?
        .as_array()?
        .iter()
        .map(Value::as_str)
        .collect::<Option<Vec<_>>>()?;
    let pattern = shrink(&pattern)?;

    let key_map = value.get("key")?.as_object()?;
    let mut key = Vec::new();
    for (k, v) in key_map {
        let ch = k.chars().next()?;
        let ingredient = parse_ingredient(v)?;
        key.push((ch, ingredient));
    }

    let result = parse_result(value.get("result")?)?;
    let category = parse_category(value.get("category"));
    let group = value
        .get("group")
        .and_then(Value::as_str)
        .map(ToString::to_string);

    Some(OwnedCraftingRecipe::Shaped {
        recipe_id: Some(recipe_id),
        category,
        group,
        show_notification: parse_show_notification(value),
        key,
        pattern,
        result,
    })
}

fn parse_shapeless(recipe_id: String, value: &Value) -> Option<OwnedCraftingRecipe> {
    let ingredients_arr = value.get("ingredients")?.as_array()?;
    let mut ingredients = Vec::new();
    for ing_val in ingredients_arr {
        ingredients.push(parse_ingredient(ing_val)?);
    }

    let result = parse_result(value.get("result")?)?;
    let category = parse_category(value.get("category"));
    let group = value
        .get("group")
        .and_then(Value::as_str)
        .map(ToString::to_string);

    Some(OwnedCraftingRecipe::Shapeless {
        recipe_id: Some(recipe_id),
        category,
        group,
        show_notification: parse_show_notification(value),
        ingredients,
        result,
    })
}

fn parse_cooking(
    recipe_id: String,
    value: &Value,
    default_cooking_time: i32,
) -> Option<OwnedCookingRecipe> {
    let ingredient = parse_ingredient(value.get("ingredient")?)?;
    let result = parse_result(value.get("result")?)?;
    let category = parse_category(value.get("category"));
    let group = value
        .get("group")
        .and_then(Value::as_str)
        .map(ToString::to_string);
    let cooking_time = value
        .get("cookingtime")
        .and_then(Value::as_i64)
        .map_or(default_cooking_time, |t| t as i32);
    let experience = value
        .get("experience")
        .and_then(Value::as_f64)
        .map_or(0.0, |e| e as f32);

    Some(OwnedCookingRecipe {
        recipe_id,
        category,
        group,
        show_notification: parse_show_notification(value),
        ingredient,
        cooking_time,
        experience,
        result,
    })
}

/// Vanilla `PotionIngredient`.
fn parse_potion_ingredient(value: &Value) -> Option<(OwnedRecipeIngredient, Option<Vec<String>>)> {
    let item = parse_ingredient(value.get("item")?)?;
    let Some(contents) = value.get("potion_contents") else {
        return Some((item, None));
    };
    let potions = match contents.get("potions")? {
        Value::String(potion) => vec![normalize_id(potion)],
        Value::Array(potions) => {
            let ids = potions.iter().map(|id| id.as_str().map(normalize_id));
            ids.collect::<Option<_>>()?
        }
        _ => return None,
    };
    Some((item, Some(potions)))
}

fn parse_brewing(recipe_id: String, value: &Value) -> Option<OwnedBrewingRecipe> {
    let (input, input_potions) = parse_potion_ingredient(value.get("input")?)?;
    let (reagent, _) = parse_potion_ingredient(value.get("reagent")?)?;
    Some(OwnedBrewingRecipe {
        recipe_id,
        input,
        input_potions,
        reagent,
        output: parse_result_stack(value.get("output")?)?,
    })
}

fn parse_transmute(recipe_id: String, value: &Value) -> Option<OwnedCraftingRecipe> {
    let category = parse_category(value.get("category"));
    let group = value
        .get("group")
        .and_then(Value::as_str)
        .map(ToString::to_string);
    let input = parse_ingredient(value.get("input")?)?;
    let material = parse_ingredient(value.get("material")?)?;
    let result = parse_result(value.get("result")?).unwrap_or(OwnedRecipeResult {
        item_id: "minecraft:filled_map".to_string(),
        count: 1,
        stack: None,
    });
    Some(OwnedCraftingRecipe::Shapeless {
        recipe_id: Some(recipe_id),
        category,
        group,
        show_notification: parse_show_notification(value),
        ingredients: vec![input, material],
        result,
    })
}

fn parse_dye(recipe_id: String, value: &Value) -> Option<OwnedCraftingRecipe> {
    let category = parse_category(value.get("category"));
    let group = value
        .get("group")
        .and_then(Value::as_str)
        .map(ToString::to_string);
    let target = parse_ingredient(value.get("target")?)?;
    let dye = parse_ingredient(value.get("dye")?)?;
    let result = parse_result(value.get("result")?)?;
    Some(OwnedCraftingRecipe::Shapeless {
        recipe_id: Some(recipe_id),
        category,
        group,
        show_notification: parse_show_notification(value),
        ingredients: vec![target, dye],
        result,
    })
}

fn parse_decorated_pot(recipe_id: String, value: &Value) -> Option<OwnedCraftingRecipe> {
    let category = parse_category(value.get("category"));
    let group = value
        .get("group")
        .and_then(Value::as_str)
        .map(ToString::to_string);
    let back = parse_ingredient(value.get("back")?)?;
    let left = parse_ingredient(value.get("left")?)?;
    let right = parse_ingredient(value.get("right")?)?;
    let front = parse_ingredient(value.get("front")?)?;
    let result = parse_result(value.get("result")?)?;
    Some(OwnedCraftingRecipe::Shaped {
        recipe_id: Some(recipe_id),
        category,
        group,
        show_notification: true,
        key: vec![('B', back), ('L', left), ('R', right), ('F', front)],
        pattern: vec![" B ".to_string(), "L R".to_string(), " F ".to_string()],
        result,
    })
}

fn parse_imbue(recipe_id: String, value: &Value) -> Option<OwnedCraftingRecipe> {
    let category = parse_category(value.get("category"));
    let group = value
        .get("group")
        .and_then(Value::as_str)
        .map(ToString::to_string);
    let material = parse_ingredient(value.get("material")?)?;
    let source = parse_ingredient(value.get("source")?)?;
    let result = parse_result(value.get("result")?)?;
    Some(OwnedCraftingRecipe::Shaped {
        recipe_id: Some(recipe_id),
        category,
        group,
        show_notification: parse_show_notification(value),
        key: vec![('#', material), ('X', source)],
        pattern: vec!["###".to_string(), "#X#".to_string(), "###".to_string()],
        result,
    })
}

fn parse_stonecutting(recipe_id: String, value: &Value) -> Option<OwnedStonecutterRecipe> {
    let group = value
        .get("group")
        .and_then(Value::as_str)
        .map(ToString::to_string);
    let ingredient = parse_ingredient(value.get("ingredient")?)?;
    let result = parse_result(value.get("result")?)?;
    Some(OwnedStonecutterRecipe {
        recipe_id,
        group,
        ingredient,
        result,
    })
}

fn parse_smithing_ingredient(value: &Value) -> Option<OwnedRecipeIngredient> {
    let item_id = |value: &Value| {
        let id = value.as_str().or_else(|| value.get("item")?.as_str())?;
        (Item::from_registry_key(id)? != &Item::AIR).then(|| normalize_id(id))
    };
    if let Some(tag) = value
        .as_str()
        .and_then(|id| id.strip_prefix('#'))
        .or_else(|| value.get("tag")?.as_str())
    {
        return Some(OwnedRecipeIngredient::Tagged(normalize_id(tag)));
    }
    if let Some(items) = value.as_array() {
        let ids = items.iter().map(item_id).collect::<Option<Vec<_>>>()?;
        return (!ids.is_empty()).then_some(OwnedRecipeIngredient::OneOf(ids));
    }
    item_id(value).map(OwnedRecipeIngredient::Simple)
}

/// Turns the tags of smithing ingredients into their items, once the tags of every enabled pack
/// are loaded. A recipe with a missing or empty tag is dropped.
pub(super) fn resolve_smithing_tags(recipes: &mut Vec<DynamicRecipe>) {
    fn resolve(ingredient: &mut OwnedRecipeIngredient) -> bool {
        if let OwnedRecipeIngredient::Tagged(tag) = ingredient {
            let items: Vec<_> = get_tag_ids(RegistryKey::Item, tag)
                .unwrap_or_default()
                .iter()
                .filter_map(|id| Item::from_id(*id))
                .map(|item| normalize_id(item.registry_key))
                .collect();
            if items.is_empty() {
                return false;
            }
            *ingredient = OwnedRecipeIngredient::OneOf(items);
        }
        true
    }

    recipes.retain_mut(|recipe| match recipe {
        DynamicRecipe::SmithingTransform(r) => {
            [r.template.as_mut(), Some(&mut r.base), r.addition.as_mut()]
                .into_iter()
                .flatten()
                .all(resolve)
        }
        DynamicRecipe::SmithingTrim(r) => [&mut r.template, &mut r.base, &mut r.addition]
            .into_iter()
            .all(resolve),
        _ => true,
    });
}

/// Reads a stack like the results of recipes. None if a component is wrong.
pub(super) fn parse_result_stack(value: &Value) -> Option<ItemStack> {
    if let Some(count) = value.get("count") {
        let count = u8::try_from(count.as_u64()?).ok()?;
        if !(1..=MAX_NBT_COUNT).contains(&count) {
            return None;
        }
    }
    let mut result_nbt = json_to_nbt_tag(value);
    if let NbtTag::Compound(result) = &mut result_nbt
        && result.get("id").is_none()
        && let Some(item) = value.get("item").and_then(Value::as_str)
    {
        result.put_string("id", item.to_owned());
    }
    if let Some(components) = value.get("components") {
        for (key, value) in components.as_object()? {
            let component = DataComponent::try_from_name(key.trim_start_matches('!'))?;
            if !component.is_persistent() {
                return None;
            }
            if key.starts_with('!') {
                if !value.as_object()?.is_empty() {
                    return None;
                }
                continue;
            }
            // Validate before the NBT reader narrows max_stack_size to u8.
            match component {
                DataComponent::MaxStackSize
                    if !(1..=u64::from(MAX_NBT_COUNT)).contains(&value.as_u64()?) =>
                {
                    return None;
                }
                DataComponent::MaxDamage if value.as_u64()? == 0 => return None,
                DataComponent::Damage if value.as_i64()? < 0 => return None,
                DataComponent::Consumable => {
                    if let Some(effects) = value.get("on_consume_effects") {
                        for effect in effects.as_array()? {
                            // Reject a recipe if the lenient NBT readers would discard an effect.
                            let decoded = ConsumeEffect::read_data(&json_to_nbt_tag(effect))?;
                            if let ConsumeEffect::ApplyEffects((effects, _)) = decoded
                                && effects.len() != effect.get("effects")?.as_array()?.len()
                            {
                                return None;
                            }
                        }
                    }
                }
                DataComponent::CustomModelData => {
                    if let Some(floats) = value.get("floats") {
                        let floats = floats
                            .as_array()?
                            .iter()
                            .map(|value| {
                                let float = value.as_f64()? as f32;
                                float.is_finite().then_some(NbtTag::Float(float))
                            })
                            .collect::<Option<Vec<_>>>()?;
                        let NbtTag::Compound(result) = &mut result_nbt else {
                            return None;
                        };
                        let Some(NbtTag::Compound(components)) =
                            result.child_tags.get_mut("components")
                        else {
                            return None;
                        };
                        let Some(NbtTag::Compound(component)) =
                            components.child_tags.get_mut(key.as_str())
                        else {
                            return None;
                        };
                        component.put("floats", NbtTag::List(floats));
                    }
                }
                _ => {}
            }
        }
    }
    let result =
        ItemStack::read_item_stack_template(&result_nbt).filter(|result| !result.is_missing())?;
    if let Some(trim) = result.get_data_component::<TrimImpl>() {
        trim.pattern_enum()?;
        trim.material_enum()?;
    }
    Some(result)
}

fn parse_smithing_transform(
    recipe_id: String,
    value: &Value,
) -> Option<OwnedSmithingTransformRecipe> {
    let template = match value.get("template") {
        Some(value) => Some(parse_smithing_ingredient(value)?),
        None => None,
    };
    let base = parse_smithing_ingredient(value.get("base")?)?;
    let addition = match value.get("addition") {
        Some(value) => Some(parse_smithing_ingredient(value)?),
        None => None,
    };
    let result = parse_result_stack(value.get("result")?)?;
    Some(OwnedSmithingTransformRecipe {
        recipe_id,
        template,
        base,
        addition,
        result,
    })
}

fn parse_smithing_trim(recipe_id: String, value: &Value) -> Option<OwnedSmithingTrimRecipe> {
    let template = parse_smithing_ingredient(value.get("template")?)?;
    let base = parse_smithing_ingredient(value.get("base")?)?;
    let addition = parse_smithing_ingredient(value.get("addition")?)?;
    let pattern = TrimPattern::from_name(value.get("pattern")?.as_str()?)?;
    Some(OwnedSmithingTrimRecipe {
        recipe_id,
        template,
        base,
        addition,
        pattern,
    })
}

#[cfg(test)]
mod tests {
    use puffkin_data::data_component_impl::PotionContentsImpl;
    use puffkin_data::item::Item;
    use puffkin_data::packet::CURRENT_MC_VERSION;
    use puffkin_data::potion::Potion;
    use puffkin_protocol::ClientPacket;
    use puffkin_protocol::codec::recipe::Recipes;
    use puffkin_protocol::java::client::play::{CRecipeBookGive, added_display_ids};
    use puffkin_util::text::TextComponent;

    use super::*;

    fn parse_recipe(namespace: &str, name: &str, json: &str) -> Option<DynamicRecipe> {
        super::parse_recipe(namespace, name, &serde_json::from_str(json).ok()?)
    }

    #[test]
    fn smithing_rejects_invalid_result_components() {
        for size in [0, 100, 257] {
            let recipe = serde_json::json!({
                "type": "smithing_transform", "base": "stick",
                "result": {"id": "oak_planks", "components": {"minecraft:max_stack_size": size}}
            });
            assert!(parse_recipe("test", "bad_size", &recipe.to_string()).is_none());
        }
    }

    #[test]
    fn smithing_preserves_custom_model_data_floats() {
        use puffkin_data::data_component_impl::CustomModelDataImpl;

        let result = serde_json::json!({
            "id": "oak_planks",
            "components": {"minecraft:custom_model_data": {"floats": [1.5, 2]}}
        });
        let stack = parse_result_stack(&result).expect("valid smithing output");
        let model = stack
            .get_data_component::<CustomModelDataImpl>()
            .expect("custom model data");
        assert_eq!(model.floats, [1.5, 2.0]);
    }

    #[test]
    fn smithing_accepts_legacy_ingredients() {
        let input = r#"{"type":"smithing_transform","template":{"item":"stick"},"base":[{"item":"diamond_sword"},"iron_sword"],"addition":{"tag":"minecraft:trimmable_armor"},"result":{"item":"minecraft:netherite_sword"}}"#;
        let mut recipes = vec![parse_recipe("test", "legacy", input).unwrap()];
        resolve_smithing_tags(&mut recipes);
        let [DynamicRecipe::SmithingTransform(recipe)] = recipes.as_slice() else {
            panic!("expected legacy smithing recipe");
        };
        assert!(recipe.template.as_ref().unwrap().match_item(&Item::STICK));
        assert!(recipe.base.match_item(&Item::DIAMOND_SWORD));
        assert!(recipe.base.match_item(&Item::IRON_SWORD));
        assert_eq!(recipe.result.item, &Item::NETHERITE_SWORD);
        assert!(
            recipe
                .addition
                .as_ref()
                .unwrap()
                .match_item(&Item::DIAMOND_CHESTPLATE)
        );
    }

    #[test]
    fn smithing_preserves_float_components() {
        use puffkin_data::data_component_impl::{
            ConsumableImpl, ConsumeEffect, FoodImpl, UseEffectsImpl,
        };

        let recipe = serde_json::json!({
            "type": "smithing_transform", "base": "stick",
            "result": {"id": "apple", "components": {
                "minecraft:food": {"nutrition": 1, "saturation": 0.6},
                "minecraft:consumable": {"animation": "eat", "consume_seconds": 0.5, "on_consume_effects": [
                    {"type":"teleport_randomly","diameter":16.0},
                    {"type":"minecraft:apply_effects","probability":0.25,"effects":[{"id":"minecraft:speed","amplifier":0,"duration":20}]},
                    {"type":"teleport_randomly"},
                    {"type":"apply_effects","effects":[]}
                ]},
                "minecraft:use_effects": {"speed_multiplier": 0.75}
            }}
        });
        let Some(DynamicRecipe::SmithingTransform(recipe)) =
            parse_recipe("test", "food", &recipe.to_string())
        else {
            panic!("expected smithing recipe with food");
        };
        let food = recipe
            .result
            .get_data_component::<FoodImpl>()
            .expect("food component");
        assert_eq!(food.nutrition, 1);
        assert_eq!(food.saturation, 0.6f32);
        let consumable = recipe
            .result
            .get_data_component::<ConsumableImpl>()
            .expect("consumable");
        let [
            ConsumeEffect::TeleportRandomly(diameter),
            ConsumeEffect::ApplyEffects((effects, probability)),
            ConsumeEffect::TeleportRandomly(default_diameter),
            ConsumeEffect::ApplyEffects((_, default_probability)),
        ] = consumable.effects.as_ref()
        else {
            panic!("expected four valid consume effects");
        };
        assert_eq!(*diameter, 16.0);
        assert_eq!(*probability, 0.25);
        assert_eq!(*default_diameter, 16.0);
        assert_eq!(*default_probability, 1.0);
        assert_eq!(effects.len(), 1);
        assert_eq!(effects[0].effect_id, "minecraft:speed");
        assert_eq!(effects[0].duration, 20);
        assert!(!effects[0].ambient);
        assert!(effects[0].show_particles && effects[0].show_icon);
        assert_eq!(
            recipe
                .result
                .get_data_component::<ConsumableImpl>()
                .expect("consumable")
                .consume_seconds,
            0.5
        );
        assert_eq!(
            recipe
                .result
                .get_data_component::<UseEffectsImpl>()
                .expect("use effects")
                .speed_multiplier,
            0.75
        );
    }

    #[test]
    fn smithing_rejects_invalid_consume_effects() {
        for effects in [
            serde_json::json!([{"type":"apply_effects","effects":[{"id":"minecraft:speed"},{"duration":20}]}]),
            serde_json::json!([{"type":"apply_effects","effects":[{"id":"minecraft:speed","duration":"invalid"}]}]),
            serde_json::json!([{"type":"apply_effects"}]),
            serde_json::json!([{"type":"apply_effects","effects":{}}]),
            serde_json::json!([{"type":"apply_effects","probability":"invalid","effects":[]}]),
            serde_json::json!([{"type":"teleport_randomly","diameter":"invalid"}]),
            serde_json::json!({}),
        ] {
            let recipe = serde_json::json!({
                "type": "smithing_transform", "base": "stick",
                "result": {"id": "apple", "components": {
                    "minecraft:consumable": {
                        "animation": "eat", "consume_seconds": 0.5,
                        "on_consume_effects": effects
                    }
                }}
            });
            assert!(
                parse_recipe("test", "bad_effect", &recipe.to_string()).is_none(),
                "{recipe}"
            );
        }
    }

    #[test]
    fn smithing_trim_requires_a_known_pattern() {
        let mut recipe = serde_json::json!({
            "type": "smithing_trim", "template": "stick", "base": "iron_helmet",
            "addition": "gold_ingot", "pattern": "test:missing"
        });
        assert!(parse_recipe("test", "trim", &recipe.to_string()).is_none());
        recipe["pattern"] = "sentry".into();
        assert!(parse_recipe("test", "trim", &recipe.to_string()).is_some());
    }

    #[test]
    fn smithing_transform_allows_omitted_ingredients_but_rejects_malformed_ones() {
        let input = r#"{"type":"smithing_transform","base":"minecraft:diamond_sword","result":{"id":"minecraft:netherite_sword"}}"#;
        let Some(DynamicRecipe::SmithingTransform(recipe)) =
            parse_recipe("test", "smithing", input)
        else {
            panic!("expected a smithing transform recipe");
        };
        assert!(recipe.template.is_none());
        assert!(recipe.addition.is_none());
        let tagged = input.replace("minecraft:diamond_sword", "#minecraft:trimmable_armor");
        let Some(DynamicRecipe::SmithingTransform(tagged_recipe)) =
            parse_recipe("test", "smithing", &tagged)
        else {
            panic!("expected a smithing transform recipe with a tag");
        };
        assert!(
            matches!(tagged_recipe.base, OwnedRecipeIngredient::Tagged(tag) if tag == "minecraft:trimmable_armor")
        );
        for invalid in [
            "42",
            "[]",
            r#"["stick",42]"#,
            r#""air""#,
            r#""test:missing""#,
        ] {
            let malformed = input.replace(r#""base""#, &format!(r#""template":{invalid},"base""#));
            assert!(parse_recipe("test", "smithing", &malformed).is_none());
        }
    }

    #[test]
    fn ingredients_name_tags_like_vanilla() {
        let gems = serde_json::json!("#test:gems");
        assert!(matches!(
            parse_ingredient(&gems),
            Some(OwnedRecipeIngredient::Tagged(tag)) if tag == "test:gems"
        ));
        let planks = serde_json::json!("#planks");
        assert!(parse_ingredient(&planks).is_some_and(|it| it.match_item(&Item::OAK_PLANKS)));
    }

    #[test]
    fn parse_shaped_recipe() {
        let json = r##"{
            "type": "minecraft:crafting_shaped",
            "group": "sword",
            "pattern": [" X ", " X ", " # "],
            "key": {
                "#": "minecraft:stick",
                "X": "minecraft:diamond"
            },
            "result": {
                "id": "minecraft:diamond_sword",
                "count": 1
            }
        }"##;

        let parsed = parse_recipe("test", "diamond_sword", json);
        assert!(parsed.is_some());
        if let Some(DynamicRecipe::Crafting(OwnedCraftingRecipe::Shaped {
            recipe_id,
            result,
            pattern,
            ..
        })) = parsed
        {
            assert_eq!(recipe_id.as_deref(), Some("test:diamond_sword"));
            assert_eq!(result.item_id, "minecraft:diamond_sword");
            assert_eq!(pattern, ["X", "X", "#"]);
        } else {
            panic!("Expected shaped recipe");
        }
    }

    #[test]
    fn crafting_result_keeps_components() {
        let json = r#"{
            "type": "minecraft:crafting_shapeless",
            "ingredients": ["minecraft:stick"],
            "result": {
                "id": "minecraft:diamond",
                "count": 2,
                "components": {"minecraft:max_stack_size": 16}
            }
        }"#;
        let Some(DynamicRecipe::Crafting(OwnedCraftingRecipe::Shapeless { result, .. })) =
            parse_recipe("test", "small_stack", json)
        else {
            panic!("Expected shapeless recipe");
        };
        let stack = result.stack.expect("result with components");
        assert_eq!(stack.item_count, 2);
        assert_eq!(stack.get_max_stack_size(), 16);
    }

    #[test]
    fn shaped_pattern_is_shrunk_like_vanilla() {
        assert_eq!(
            shrink(&[" # ", " I "]),
            Some(vec!["#".to_string(), "I".to_string()])
        );
        assert_eq!(
            shrink(&["###", "   ", "###"]),
            Some(vec![
                "###".to_string(),
                "   ".to_string(),
                "###".to_string()
            ])
        );
        assert_eq!(shrink(&["   ", "  #"]), Some(vec!["#".to_string()]));
        assert_eq!(shrink(&["##", "#"]), None);
        assert_eq!(shrink(&["   "]), None);
        assert_eq!(shrink(&["  # "]), None);
        assert_eq!(shrink(&["#", "#", "#", "#"]), None);
    }

    #[test]
    fn parse_shapeless_recipe() {
        let json = r#"{
            "type": "minecraft:crafting_shapeless",
            "ingredients": ["minecraft:oak_log"],
            "result": {
                "id": "minecraft:oak_planks",
                "count": 4
            }
        }"#;

        let parsed = parse_recipe("minecraft", "oak_planks_from_oak_log", json);
        assert!(parsed.is_some());
        if let Some(DynamicRecipe::Crafting(OwnedCraftingRecipe::Shapeless {
            recipe_id,
            result,
            ingredients,
            ..
        })) = parsed
        {
            assert_eq!(
                recipe_id.as_deref(),
                Some("minecraft:oak_planks_from_oak_log")
            );
            assert_eq!(result.item_id, "minecraft:oak_planks");
            assert_eq!(result.count, 4);
            assert_eq!(ingredients.len(), 1);
        } else {
            panic!("Expected shapeless recipe");
        }
    }

    /// Vanilla reads the field in `Recipe.CommonInfo`, for every kind of recipe in the book.
    #[test]
    fn recipes_can_hide_their_notification() {
        const NOTIFICATION: u8 = 1;
        const HIGHLIGHT: u8 = 2;
        let flags = |recipe: &serde_json::Value| {
            let recipe = parse_recipe("test", "quiet", &recipe.to_string()).unwrap();
            let recipes = Recipes {
                added: vec![recipe],
                ..Default::default()
            };
            let ids = added_display_ids(&recipes.added, |_| true);
            let mut packet = Vec::new();
            CRecipeBookGive::new(&recipes, &ids)
                .write_packet_data(&mut packet, &CURRENT_MC_VERSION)
                .unwrap();
            // The flags of the only recipe, before whether it replaces the others
            packet[packet.len() - 2]
        };
        for kind in [
            "crafting_shaped",
            "crafting_shapeless",
            "crafting_transmute",
            "crafting_dye",
            "crafting_imbue",
            "smelting",
            "blasting",
            "smoking",
            "campfire_cooking",
        ] {
            let mut recipe = serde_json::json!({
                "type": kind,
                "pattern": ["#"], "key": {"#": "apple"},
                "ingredients": ["apple"],
                "ingredient": "apple",
                "input": "apple", "material": "stick",
                "target": "apple", "dye": "red_dye",
                "source": "stick",
                "result": {"id": "emerald"}
            });
            assert_eq!(flags(&recipe), NOTIFICATION | HIGHLIGHT, "{kind}");
            recipe["show_notification"] = false.into();
            assert_eq!(flags(&recipe), HIGHLIGHT, "{kind}");
        }
    }

    #[test]
    fn parse_smelting_recipe() {
        let json = r#"{
            "type": "minecraft:smelting",
            "ingredient": "minecraft:raw_iron",
            "result": {
                "id": "minecraft:iron_ingot"
            },
            "experience": 0.7,
            "cookingtime": 200
        }"#;

        let parsed = parse_recipe("minecraft", "iron_ingot_from_smelting_raw_iron", json);
        assert!(parsed.is_some());
        if let Some(DynamicRecipe::Cooking(OwnedCookingRecipeType::Smelting(cooking))) = parsed {
            assert_eq!(
                cooking.recipe_id,
                "minecraft:iron_ingot_from_smelting_raw_iron"
            );
            assert_eq!(cooking.result.item_id, "minecraft:iron_ingot");
            assert_eq!(cooking.cooking_time, 200);
        } else {
            panic!("Expected smelting recipe");
        }
    }

    #[test]
    fn parse_brewing_recipe() {
        let json = r#"{
            "type": "minecraft:brewing",
            "input": {
                "item": "minecraft:potion",
                "potion_contents": {
                    "potions": "minecraft:water"
                }
            },
            "output": {
                "components": {
                    "minecraft:custom_name": "Brew",
                    "minecraft:potion_contents": {
                        "potion": "minecraft:awkward"
                    }
                },
                "id": "minecraft:potion"
            },
            "reagent": {
                "item": "minecraft:nether_wart"
            }
        }"#;

        let parsed = parse_recipe("minecraft", "brewing/potion_water_nether_wart", json);
        assert!(parsed.is_some());
        if let Some(DynamicRecipe::Brewing(brewing)) = parsed {
            assert_eq!(
                brewing.recipe_id,
                "minecraft:brewing/potion_water_nether_wart"
            );
            assert!(brewing.input.match_item(&Item::POTION));
            assert_eq!(
                brewing.input_potions,
                Some(vec!["minecraft:water".to_owned()])
            );
            assert!(brewing.reagent.match_item(&Item::NETHER_WART));
            assert_eq!(brewing.output.item, &Item::POTION);
            let contents = brewing.output.get_data_component::<PotionContentsImpl>();
            assert_eq!(
                contents.and_then(|contents| contents.potion_id),
                Some(Potion::AWKWARD.id.into())
            );
            let name = brewing.output.get_custom_name().cloned();
            assert_eq!(name.map(TextComponent::get_text).as_deref(), Some("Brew"));
        } else {
            panic!("Expected brewing recipe");
        }
    }
}
