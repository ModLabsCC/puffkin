use std::{collections::BTreeMap, fs};

use crate::loot_table::Generator as LootConditionGenerator;
use heck::{ToPascalCase, ToShoutySnakeCase};
use proc_macro2::{Ident, TokenStream};
use puffkin_util::text::TextComponent;
use puffkin_util::text::TextContent::Translate;
use quote::{format_ident, quote};
use serde::Deserialize;

/// Raw deserialization shape for a single enchantment entry from `enchantment/*.json`.
#[derive(Deserialize)]
pub struct Enchantment {
    /// Numeric registry ID for this enchantment.
    #[serde(default)]
    pub id: u8,
    /// Anvil repair cost multiplier added when applying this enchantment.
    pub anvil_cost: u32,
    /// Tag path (prefixed with `#`) of items that support this enchantment.
    pub supported_items: String,
    /// Optional tag path (prefixed with `#`) of primary items for enchanting table.
    #[serde(default)]
    pub primary_items: Option<String>,
    /// Display name component for this enchantment (typically a translation key).
    pub description: TextComponent,
    /// Optional exclusive-set tag; enchantments in the same set are mutually incompatible.
    pub exclusive_set: Option<String>,
    /// Maximum level this enchantment can reach.
    pub max_level: i32,
    /// Equipment slots this enchantment's attribute modifiers apply to.
    pub slots: Vec<AttributeModifierSlot>,
    /// The weight of this enchantment (used for random selection).
    pub weight: i32,
    /// The minimum cost to get this enchantment.
    pub min_cost: Cost,
    /// The maximum cost to get this enchantment.
    pub max_cost: Cost,
    /// Data-driven effects map.
    #[serde(default)]
    pub effects: serde_json::Map<String, serde_json::Value>,
}

#[derive(Deserialize, Clone, Copy)]
pub struct Cost {
    pub base: i32,
    pub per_level_above_first: i32,
}

/// Equipment slot category that an enchantment's attribute modifier applies to.
#[derive(Deserialize, Clone)]
#[serde(rename_all = "lowercase")]
pub enum AttributeModifierSlot {
    Any,
    MainHand,
    OffHand,
    Hand,
    Feet,
    Legs,
    Chest,
    Head,
    Armor,
    Body,
    Saddle,
}

impl AttributeModifierSlot {
    /// Converts this slot variant into a `TokenStream` for use in generated code.
    pub fn to_tokens(&self) -> TokenStream {
        match self {
            Self::Any => quote! { AttributeModifierSlot::Any },
            Self::MainHand => quote! { AttributeModifierSlot::MainHand },
            Self::OffHand => quote! { AttributeModifierSlot::OffHand },
            Self::Hand => quote! { AttributeModifierSlot::Hand },
            Self::Feet => quote! { AttributeModifierSlot::Feet },
            Self::Legs => quote! { AttributeModifierSlot::Legs },
            Self::Chest => quote! { AttributeModifierSlot::Chest },
            Self::Head => quote! { AttributeModifierSlot::Head },
            Self::Armor => quote! { AttributeModifierSlot::Armor },
            Self::Body => quote! { AttributeModifierSlot::Body },
            Self::Saddle => quote! { AttributeModifierSlot::Saddle },
        }
    }
}

fn parse_attribute_operation(operation: &str) -> TokenStream {
    match operation {
        "add_value" => quote! { Operation::AddValue },
        "add_multiplied_base" => quote! { Operation::AddMultipliedBase },
        "add_multiplied_total" => quote! { Operation::AddMultipliedTotal },
        other => panic!("unknown attribute operation {other:?}"),
    }
}

fn parse_attribute_effects(val: Option<&serde_json::Value>) -> TokenStream {
    let effects: Vec<TokenStream> = val
        .and_then(serde_json::Value::as_array)
        .map(|effects| {
            effects
                .iter()
                .map(|effect| {
                    let attribute = format_ident!(
                        "{}",
                        effect["attribute"]
                            .as_str()
                            .unwrap()
                            .strip_prefix("minecraft:")
                            .unwrap()
                            .to_uppercase()
                    );
                    let id = effect["id"].as_str().unwrap();
                    let amount =
                        parse_level_based_value(effect.get("amount").unwrap_or_else(|| {
                            panic!("attribute effect needs `amount`: {effect}")
                        }));
                    let operation =
                        parse_attribute_operation(effect["operation"].as_str().unwrap());
                    quote! {
                        EnchantmentAttributeEffect {
                            attribute: &Attributes::#attribute,
                            id: #id,
                            amount: #amount,
                            operation: #operation,
                        }
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    quote! { &[#(#effects),*] }
}

/// Reads a required float field of a level-based value; missing data fails generation.
fn level_based_f32(obj: &serde_json::Map<String, serde_json::Value>, key: &str, ty: &str) -> f32 {
    obj.get(key)
        .and_then(serde_json::Value::as_f64)
        .unwrap_or_else(|| panic!("{ty} level-based value needs a numeric `{key}`: {obj:?}"))
        as f32
}

/// Parses a required nested level-based value field.
fn level_based_field(
    obj: &serde_json::Map<String, serde_json::Value>,
    key: &str,
    ty: &str,
) -> TokenStream {
    parse_level_based_value(
        obj.get(key)
            .unwrap_or_else(|| panic!("{ty} level-based value needs `{key}`: {obj:?}")),
    )
}

/// Vanilla `LevelBasedValue`: a bare number or one of the typed forms below. Missing fields
/// and unknown forms fail generation instead of silently becoming zero.
fn parse_level_based_value(val: &serde_json::Value) -> TokenStream {
    if let Some(num) = val.as_f64() {
        let num_f32 = num as f32;
        return quote! { LevelBasedValue::Constant(#num_f32) };
    }

    let Some(obj) = val.as_object() else {
        panic!("level-based value must be a number or an object: {val}");
    };
    let val_type = obj
        .get("type")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_else(|| panic!("level-based value needs a `type`: {val}"));
    match val_type {
        "minecraft:linear" => {
            let base = level_based_f32(obj, "base", val_type);
            let per_level = level_based_f32(obj, "per_level_above_first", val_type);
            quote! {
                LevelBasedValue::Linear {
                    base: #base,
                    per_level_above_first: #per_level,
                }
            }
        }
        "minecraft:clamped" => {
            let inner = level_based_field(obj, "value", val_type);
            let min = level_based_f32(obj, "min", val_type);
            let max = level_based_f32(obj, "max", val_type);
            quote! {
                LevelBasedValue::Clamped {
                    value: &#inner,
                    min: #min,
                    max: #max,
                }
            }
        }
        "minecraft:fraction" => {
            let num = level_based_field(obj, "numerator", val_type);
            let denom = level_based_field(obj, "denominator", val_type);
            quote! {
                LevelBasedValue::Fraction {
                    numerator: &#num,
                    denominator: &#denom,
                }
            }
        }
        "minecraft:levels_squared" => {
            let added = level_based_f32(obj, "added", val_type);
            quote! {
                LevelBasedValue::LevelsSquared { added: #added }
            }
        }
        "minecraft:exponent" => {
            let base = level_based_field(obj, "base", val_type);
            let power = level_based_field(obj, "power", val_type);
            quote! {
                LevelBasedValue::Exponent {
                    base: &#base,
                    power: &#power,
                }
            }
        }
        "minecraft:lookup" => {
            let values: Vec<f32> = obj
                .get("values")
                .and_then(serde_json::Value::as_array)
                .unwrap_or_else(|| panic!("lookup level-based value needs a `values` list: {val}"))
                .iter()
                .map(|x| {
                    x.as_f64()
                        .unwrap_or_else(|| panic!("lookup `values` must be numbers: {val}"))
                        as f32
                })
                .collect();
            let fallback = level_based_field(obj, "fallback", val_type);
            quote! {
                LevelBasedValue::Lookup {
                    values: &[#(#values),*],
                    fallback: &#fallback,
                }
            }
        }
        other => panic!("unsupported level-based value type {other}: {val}"),
    }
}

fn parse_particle(v: &serde_json::Value) -> TokenStream {
    let type_str = if let Some(s) = v.as_str() {
        s
    } else {
        v.get("type").and_then(|s| s.as_str()).unwrap_or("")
    };
    let raw = type_str.strip_prefix("minecraft:").unwrap_or(type_str);
    let ident = format_ident!("{}", raw.to_pascal_case());
    quote! { crate::particle::Particle::#ident }
}

fn parse_position_source(v: Option<&serde_json::Value>) -> (TokenStream, f32, f32) {
    let obj = v.and_then(|val| val.as_object());
    let type_str = obj
        .and_then(|o| o.get("type"))
        .and_then(|s| s.as_str())
        .unwrap_or("entity_position");
    let offset = obj
        .and_then(|o| o.get("offset"))
        .and_then(|n| n.as_f64())
        .unwrap_or(0.0) as f32;
    let scale = obj
        .and_then(|o| o.get("scale"))
        .and_then(|n| n.as_f64())
        .unwrap_or(1.0) as f32;
    let type_token = match type_str {
        "in_bounding_box" => quote! { PositionSourceType::InBoundingBox },
        _ => quote! { PositionSourceType::EntityPosition },
    };
    (type_token, offset, scale)
}

fn parse_float_provider(v: &serde_json::Value) -> TokenStream {
    if let Some(f) = v.as_f64() {
        let f = f as f32;
        quote! { puffkin_util::math::float_provider::FloatProvider::Constant(#f) }
    } else if let Some(type_str) = v.get("type").and_then(|s| s.as_str()) {
        match type_str {
            "minecraft:constant" => {
                let val = v.get("value").and_then(|n| n.as_f64()).unwrap_or(0.0) as f32;
                quote! { puffkin_util::math::float_provider::FloatProvider::Constant(#val) }
            }
            "minecraft:uniform" => {
                let min = v
                    .get("min_inclusive")
                    .and_then(|n| n.as_f64())
                    .unwrap_or(0.0) as f32;
                let max = v
                    .get("max_exclusive")
                    .and_then(|n| n.as_f64())
                    .unwrap_or(0.0) as f32;
                quote! {
                    puffkin_util::math::float_provider::FloatProvider::Object(
                        puffkin_util::math::float_provider::NormalFloatProvider::Uniform(
                            puffkin_util::math::float_provider::UniformFloatProvider::new(#min, #max)
                        )
                    )
                }
            }
            "minecraft:trapezoid" => {
                let min = v.get("min").and_then(|n| n.as_f64()).unwrap_or(0.0) as f32;
                let max = v.get("max").and_then(|n| n.as_f64()).unwrap_or(0.0) as f32;
                let plateau = v.get("plateau").and_then(|n| n.as_f64()).unwrap_or(0.0) as f32;
                quote! {
                    puffkin_util::math::float_provider::FloatProvider::Object(
                        puffkin_util::math::float_provider::NormalFloatProvider::Trapezoid(
                            puffkin_util::math::float_provider::TrapezoidFloatProvider::new(#min, #max, #plateau)
                        )
                    )
                }
            }
            _ => quote! { puffkin_util::math::float_provider::FloatProvider::Constant(0.0) },
        }
    } else {
        quote! { puffkin_util::math::float_provider::FloatProvider::Constant(0.0) }
    }
}

fn parse_velocity_source(v: Option<&serde_json::Value>) -> (f32, TokenStream) {
    let obj = v.and_then(|val| val.as_object());
    let movement_scale = obj
        .and_then(|o| o.get("movement_scale"))
        .and_then(|n| n.as_f64())
        .unwrap_or(0.0) as f32;
    let base = obj.and_then(|o| o.get("base"));
    let base_token = match base {
        Some(b) => parse_float_provider(b),
        None => quote! { puffkin_util::math::float_provider::FloatProvider::Constant(0.0) },
    };
    (movement_scale, base_token)
}

fn parse_vec3(v: Option<&serde_json::Value>) -> (f64, f64, f64) {
    let arr = v.and_then(|val| val.as_array());
    if let Some(a) = arr {
        let x = a.first().and_then(|n| n.as_f64()).unwrap_or(0.0);
        let y = a.get(1).and_then(|n| n.as_f64()).unwrap_or(0.0);
        let z = a.get(2).and_then(|n| n.as_f64()).unwrap_or(0.0);
        (x, y, z)
    } else {
        (0.0, 0.0, 0.0)
    }
}

pub(crate) fn parse_entity_effect(val: &serde_json::Value) -> TokenStream {
    if let Some(obj) = val.as_object() {
        let eff_type = obj.get("type").and_then(|t| t.as_str()).unwrap_or("");
        match eff_type {
            "minecraft:ignite" => {
                let dur = parse_level_based_value(
                    obj.get("duration").unwrap_or(&serde_json::Value::Null),
                );
                quote! { EnchantmentEntityEffect::Ignite { duration: #dur } }
            }
            "minecraft:damage_entity" => {
                let min_damage = parse_level_based_value(
                    obj.get("min_damage")
                        .or_else(|| obj.get("damage"))
                        .unwrap_or(&serde_json::Value::Null),
                );
                let max_damage = parse_level_based_value(
                    obj.get("max_damage")
                        .or_else(|| obj.get("damage"))
                        .unwrap_or(&serde_json::Value::Null),
                );
                let damage_type = obj.get("damage_type").and_then(|s| s.as_str());
                let damage_type_token = match damage_type {
                    Some(dt) => {
                        let dt_raw = dt.strip_prefix("minecraft:").unwrap_or(dt);
                        let dt_ident = format_ident!("{}", dt_raw.to_shouty_snake_case());
                        quote! { Some(&crate::damage::DamageType::#dt_ident) }
                    }
                    None => quote! { None },
                };
                quote! {
                    EnchantmentEntityEffect::DamageEntity {
                        min_damage: #min_damage,
                        max_damage: #max_damage,
                        damage_type: #damage_type_token,
                    }
                }
            }
            "minecraft:attribute" => {
                let id = obj.get("id").and_then(|s| s.as_str()).unwrap_or("");
                let attribute = obj.get("attribute").and_then(|s| s.as_str()).unwrap_or("");
                let attribute = attribute.strip_prefix("minecraft:").unwrap_or(attribute);
                let attribute =
                    format_ident!("{}", attribute.replace('.', "_").to_shouty_snake_case());
                let amount =
                    parse_level_based_value(obj.get("amount").unwrap_or(&serde_json::Value::Null));
                let operation = parse_attribute_operation(
                    obj.get("operation")
                        .and_then(|s| s.as_str())
                        .unwrap_or_default(),
                );
                quote! {
                    EnchantmentEntityEffect::Attribute {
                        id: #id,
                        attribute: &crate::attributes::Attributes::#attribute,
                        amount: #amount,
                        operation: #operation,
                    }
                }
            }
            "minecraft:change_item_damage" => {
                let amount =
                    parse_level_based_value(obj.get("amount").unwrap_or(&serde_json::Value::Null));
                quote! {
                    EnchantmentEntityEffect::ChangeItemDamage {
                        amount: #amount,
                    }
                }
            }
            "minecraft:play_sound" => {
                let sounds: Vec<&str> = match obj.get("sound") {
                    Some(serde_json::Value::String(sound)) => vec![sound.as_str()],
                    Some(serde_json::Value::Array(sounds)) => {
                        sounds.iter().filter_map(|sound| sound.as_str()).collect()
                    }
                    _ => Vec::new(),
                };
                let one = serde_json::Value::from(1.0);
                let volume = parse_float_provider(obj.get("volume").unwrap_or(&one));
                let pitch = parse_float_provider(obj.get("pitch").unwrap_or(&one));
                quote! {
                    EnchantmentEntityEffect::PlaySound {
                        sounds: &[#(#sounds),*],
                        volume: #volume,
                        pitch: #pitch,
                    }
                }
            }
            "minecraft:replace_block" => {
                let offset = parse_offset(val);
                let event = obj.get("trigger_game_event").and_then(|s| s.as_str());
                let event_token = match event {
                    Some(ev) => {
                        let ev_raw = ev.strip_prefix("minecraft:").unwrap_or(ev);
                        let ev_ident = format_ident!("{}", ev_raw.to_pascal_case());
                        quote! { Some(crate::game_event::GameEvent::#ev_ident) }
                    }
                    None => quote! { None },
                };
                let block_state = parse_block_state(&obj["block_state"]);
                let predicate = parse_optional_block_predicate(obj.get("predicate"));
                quote! {
                    EnchantmentEntityEffect::ReplaceBlock {
                        offset: #offset,
                        predicate: #predicate,
                        block_state: #block_state,
                        trigger_game_event: #event_token,
                    }
                }
            }
            "minecraft:set_block_properties" => {
                let offset = parse_offset(val);
                let event = obj.get("trigger_game_event").and_then(|s| s.as_str());
                let event_token = match event {
                    Some(ev) => {
                        let ev_raw = ev.strip_prefix("minecraft:").unwrap_or(ev);
                        let ev_ident = format_ident!("{}", ev_raw.to_pascal_case());
                        quote! { Some(crate::game_event::GameEvent::#ev_ident) }
                    }
                    None => quote! { None },
                };
                let properties_obj = obj.get("properties").and_then(|p| p.as_object());
                let properties_tokens: Vec<_> = properties_obj
                    .map(|o| {
                        o.iter()
                            .map(|(k, v)| {
                                let val_str = v.as_str().unwrap_or("");
                                quote! { (#k, #val_str) }
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                quote! {
                    EnchantmentEntityEffect::SetBlockProperties {
                        properties: &[#(#properties_tokens),*],
                        offset: #offset,
                        trigger_game_event: #event_token,
                    }
                }
            }
            "minecraft:replace_disk" => {
                let radius =
                    parse_level_based_value(obj.get("radius").unwrap_or(&serde_json::Value::Null));
                let height =
                    parse_level_based_value(obj.get("height").unwrap_or(&serde_json::Value::Null));
                let offset = parse_offset(val);
                let event = obj.get("trigger_game_event").and_then(|s| s.as_str());
                let event_token = match event {
                    Some(ev) => {
                        let ev_raw = ev.strip_prefix("minecraft:").unwrap_or(ev);
                        let ev_ident = format_ident!("{}", ev_raw.to_pascal_case());
                        quote! { Some(crate::game_event::GameEvent::#ev_ident) }
                    }
                    None => quote! { None },
                };
                let block_state_token = parse_block_state(&obj["block_state"]);
                let predicate_token = parse_optional_block_predicate(obj.get("predicate"));
                quote! {
                    EnchantmentEntityEffect::ReplaceDisk {
                        radius: #radius,
                        height: #height,
                        offset: #offset,
                        predicate: #predicate_token,
                        block_state: #block_state_token,
                        trigger_game_event: #event_token,
                    }
                }
            }
            "minecraft:summon_entity" => {
                let entity_token = parse_holder_set(&obj["entity"], "EntityType", |name| {
                    quote! { crate::entity::EntityType::#name.id }
                });
                let join_team = obj
                    .get("join_team")
                    .and_then(|b| b.as_bool())
                    .unwrap_or(false);
                quote! {
                    EnchantmentEntityEffect::SummonEntity {
                        entity_types: #entity_token,
                        join_team: #join_team,
                    }
                }
            }
            "minecraft:spawn_particles" => {
                let particle_val = obj.get("particle").unwrap_or(&serde_json::Value::Null);
                let particle_token = parse_particle(particle_val);
                let (h_pos_type, h_pos_off, h_pos_scale) =
                    parse_position_source(obj.get("horizontal_position"));
                let (v_pos_type, v_pos_off, v_pos_scale) =
                    parse_position_source(obj.get("vertical_position"));
                let (h_vel_scale, h_vel_base) =
                    parse_velocity_source(obj.get("horizontal_velocity"));
                let (v_vel_scale, v_vel_base) = parse_velocity_source(obj.get("vertical_velocity"));
                let speed_token =
                    parse_float_provider(obj.get("speed").unwrap_or(&serde_json::Value::Null));

                quote! {
                    EnchantmentEntityEffect::SpawnParticles {
                        particle: #particle_token,
                        horizontal_position: PositionSource {
                            source_type: #h_pos_type,
                            offset: #h_pos_off,
                            scale: #h_pos_scale,
                        },
                        vertical_position: PositionSource {
                            source_type: #v_pos_type,
                            offset: #v_pos_off,
                            scale: #v_pos_scale,
                        },
                        horizontal_velocity: VelocitySource {
                            movement_scale: #h_vel_scale,
                            base: #h_vel_base,
                        },
                        vertical_velocity: VelocitySource {
                            movement_scale: #v_vel_scale,
                            base: #v_vel_base,
                        },
                        speed: #speed_token,
                    }
                }
            }
            "minecraft:run_function" => {
                let function = obj.get("function").and_then(|s| s.as_str()).unwrap_or("");
                quote! {
                    EnchantmentEntityEffect::RunFunction {
                        function: #function,
                    }
                }
            }
            "minecraft:apply_exhaustion" => {
                let amount =
                    parse_level_based_value(obj.get("amount").unwrap_or(&serde_json::Value::Null));
                quote! {
                    EnchantmentEntityEffect::ApplyExhaustion {
                        amount: #amount,
                    }
                }
            }
            "minecraft:apply_impulse" => {
                let (dir_x, dir_y, dir_z) = parse_vec3(obj.get("direction"));
                let (scale_x, scale_y, scale_z) = parse_vec3(obj.get("coordinate_scale"));
                let mag = parse_level_based_value(
                    obj.get("magnitude").unwrap_or(&serde_json::Value::Null),
                );
                quote! {
                    EnchantmentEntityEffect::ApplyImpulse {
                        direction: puffkin_util::math::vector3::Vector3::new(#dir_x, #dir_y, #dir_z),
                        coordinate_scale: puffkin_util::math::vector3::Vector3::new(#scale_x, #scale_y, #scale_z),
                        magnitude: #mag,
                    }
                }
            }
            "minecraft:apply_mob_effect" => {
                let to_apply = parse_holder_set(&obj["to_apply"], "StatusEffect", |name| {
                    quote! { crate::effect::StatusEffect::#name.id as u16 }
                });
                let min_duration = parse_level_based_value(
                    obj.get("min_duration").unwrap_or(&serde_json::Value::Null),
                );
                let max_duration = parse_level_based_value(
                    obj.get("max_duration").unwrap_or(&serde_json::Value::Null),
                );
                let min_amplifier = parse_level_based_value(
                    obj.get("min_amplifier").unwrap_or(&serde_json::Value::Null),
                );
                let max_amplifier = parse_level_based_value(
                    obj.get("max_amplifier").unwrap_or(&serde_json::Value::Null),
                );
                quote! {
                    EnchantmentEntityEffect::ApplyMobEffect {
                        to_apply: #to_apply,
                        min_duration: #min_duration,
                        max_duration: #max_duration,
                        min_amplifier: #min_amplifier,
                        max_amplifier: #max_amplifier,
                    }
                }
            }
            "minecraft:explode" => {
                let attribute_to_user = obj
                    .get("attribute_to_user")
                    .and_then(|b| b.as_bool())
                    .unwrap_or(false);
                let damage_type = obj.get("damage_type").and_then(|s| s.as_str());
                let damage_type_token = match damage_type {
                    Some(dt) => {
                        let dt_raw = dt.strip_prefix("minecraft:").unwrap_or(dt);
                        let dt_ident = format_ident!("{}", dt_raw.to_shouty_snake_case());
                        quote! { Some(&crate::damage::DamageType::#dt_ident) }
                    }
                    None => quote! { None },
                };
                let knockback_multiplier =
                    obj.get("knockback_multiplier").map(parse_level_based_value);
                let knockback_token = match knockback_multiplier {
                    Some(kb) => quote! { Some(#kb) },
                    None => quote! { None },
                };
                let immune_blocks_token = obj.get("immune_blocks").map_or_else(
                    || quote! { None },
                    |blocks| {
                        let blocks = parse_block_set(blocks);
                        quote! { Some(#blocks) }
                    },
                );
                let (offset_x, offset_y, offset_z) = parse_vec3(obj.get("offset"));
                let offset = quote! {
                    puffkin_util::math::vector3::Vector3::new(#offset_x, #offset_y, #offset_z)
                };
                let radius =
                    parse_level_based_value(obj.get("radius").unwrap_or(&serde_json::Value::Null));
                let create_fire = obj
                    .get("create_fire")
                    .and_then(|b| b.as_bool())
                    .unwrap_or(false);
                let block_interaction = obj
                    .get("block_interaction")
                    .and_then(|s| s.as_str())
                    .unwrap_or("none");
                let small_particle = obj.get("small_particle").and_then(|p| {
                    p.get("type")
                        .and_then(|t| t.as_str())
                        .or_else(|| p.as_str())
                });
                let small_particle_token = match small_particle {
                    Some(p) => {
                        let p_raw = p.strip_prefix("minecraft:").unwrap_or(p);
                        let p_ident = format_ident!("{}", p_raw.to_pascal_case());
                        quote! { Some(crate::particle::Particle::#p_ident) }
                    }
                    None => quote! { None },
                };
                let large_particle = obj.get("large_particle").and_then(|p| {
                    p.get("type")
                        .and_then(|t| t.as_str())
                        .or_else(|| p.as_str())
                });
                let large_particle_token = match large_particle {
                    Some(p) => {
                        let p_raw = p.strip_prefix("minecraft:").unwrap_or(p);
                        let p_ident = format_ident!("{}", p_raw.to_pascal_case());
                        quote! { Some(crate::particle::Particle::#p_ident) }
                    }
                    None => quote! { None },
                };
                let sound = obj.get("sound").and_then(|s| s.as_str());
                let sound_token = match sound {
                    Some(s) => {
                        let s_raw = s.strip_prefix("minecraft:").unwrap_or(s);
                        let s_ident = format_ident!("{}", s_raw.to_pascal_case());
                        quote! { Some(crate::sound::Sound::#s_ident) }
                    }
                    None => quote! { None },
                };

                quote! {
                    EnchantmentEntityEffect::Explode {
                        attribute_to_user: #attribute_to_user,
                        damage_type: #damage_type_token,
                        knockback_multiplier: #knockback_token,
                        immune_blocks: #immune_blocks_token,
                        offset: #offset,
                        radius: #radius,
                        create_fire: #create_fire,
                        block_interaction: #block_interaction,
                        small_particle: #small_particle_token,
                        large_particle: #large_particle_token,
                        sound: #sound_token,
                    }
                }
            }
            "minecraft:all_of" => {
                let inner: Vec<TokenStream> = obj
                    .get("effects")
                    .and_then(|arr| arr.as_array())
                    .map(|arr| arr.iter().map(parse_entity_effect).collect())
                    .unwrap_or_default();
                quote! { EnchantmentEntityEffect::AllOf { effects: &[#(#inner),*] } }
            }
            other => panic!("unsupported enchantment entity effect {other:?}"),
        }
    } else {
        panic!("enchantment entity effect must be an object: {val}")
    }
}

fn parse_value_effect(val: &serde_json::Value) -> TokenStream {
    let field = |name: &str| parse_level_based_value(&val[name]);
    match val["type"].as_str().unwrap_or_default() {
        "minecraft:add" => {
            let value = field("value");
            quote! { EnchantmentValueEffect::Add { value: #value } }
        }
        "minecraft:multiply" => {
            let factor = field("factor");
            quote! { EnchantmentValueEffect::Multiply { factor: #factor } }
        }
        "minecraft:set" => {
            let value = field("value");
            quote! { EnchantmentValueEffect::Set { value: #value } }
        }
        "minecraft:remove_binomial" => {
            let chance = field("chance");
            quote! { EnchantmentValueEffect::RemoveBinomial { chance: #chance } }
        }
        "minecraft:exponential" => {
            let base = field("base");
            let exponent = field("exponent");
            quote! { EnchantmentValueEffect::Exponential { base: #base, exponent: #exponent } }
        }
        "minecraft:all_of" => {
            let effects = val["effects"].as_array().unwrap();
            let effects = effects.iter().map(parse_value_effect);
            quote! { EnchantmentValueEffect::AllOf { effects: &[#(#effects),*] } }
        }
        other => panic!("unsupported enchantment value effect {other:?}"),
    }
}

fn parse_conditional_entity_effects(
    val: Option<&serde_json::Value>,
    generator: &mut LootConditionGenerator,
) -> TokenStream {
    parse_conditional_effects(val, generator, parse_entity_effect)
}

fn parse_conditional_effects(
    val: Option<&serde_json::Value>,
    generator: &mut LootConditionGenerator,
    parse_effect: impl Fn(&serde_json::Value) -> TokenStream,
) -> TokenStream {
    let effects: Vec<TokenStream> = val
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .map(|item| {
                    let eff_tokens = parse_effect(item.get("effect").unwrap_or(item));
                    let requirements = parse_requirements(item, generator);
                    quote! { ConditionalEffect { effect: #eff_tokens, requirements: #requirements } }
                })
                .collect()
        })
        .unwrap_or_default();
    quote! { &[#(#effects),*] }
}

pub(crate) fn parse_requirements(
    item: &serde_json::Value,
    generator: &mut LootConditionGenerator,
) -> TokenStream {
    item.get("requirements").map_or_else(
        || quote! { None },
        |requirements| {
            let condition = puffkin_util::loot_table::parser::parse_condition(requirements)
                .expect("unsupported enchantment requirement");
            let condition = generator.condition(&condition);
            quote! { Some(#condition) }
        },
    )
}

fn parse_targeted_conditional_entity_effects(
    val: Option<&serde_json::Value>,
    generator: &mut LootConditionGenerator,
) -> TokenStream {
    let effects: Vec<TokenStream> = val
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .map(|item| {
                    let eff = item.get("effect").unwrap_or(item);
                    let eff_tokens = parse_entity_effect(eff);
                    let enchanted = match item.get("enchanted").and_then(|e| e.as_str()) {
                        Some("attacker") => quote! { Some(EnchantmentTarget::Attacker) },
                        Some("damaging_entity") => {
                            quote! { Some(EnchantmentTarget::DamagingEntity) }
                        }
                        Some("victim") => quote! { Some(EnchantmentTarget::Victim) },
                        _ => quote! { None },
                    };
                    let affected = match item.get("affected").and_then(|e| e.as_str()) {
                        Some("attacker") => quote! { Some(EnchantmentTarget::Attacker) },
                        Some("damaging_entity") => {
                            quote! { Some(EnchantmentTarget::DamagingEntity) }
                        }
                        Some("victim") => quote! { Some(EnchantmentTarget::Victim) },
                        _ => quote! { None },
                    };
                    let requirements = parse_requirements(item, generator);
                    quote! {
                        TargetedConditionalEffect {
                            enchanted: #enchanted,
                            affected: #affected,
                            effect: #eff_tokens,
                            requirements: #requirements,
                        }
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    quote! { &[#(#effects),*] }
}

fn parse_conditional_value_effects(
    val: Option<&serde_json::Value>,
    generator: &mut LootConditionGenerator,
) -> TokenStream {
    parse_conditional_effects(val, generator, parse_value_effect)
}

fn parse_targeted_conditional_value_effects(
    val: Option<&serde_json::Value>,
    generator: &mut LootConditionGenerator,
) -> TokenStream {
    let effects: Vec<TokenStream> = val
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .map(|item| {
                    let eff = item.get("effect").unwrap_or(item);
                    let eff_tokens = parse_value_effect(eff);
                    let enchanted = match item.get("enchanted").and_then(|e| e.as_str()) {
                        Some("attacker") => quote! { Some(EnchantmentTarget::Attacker) },
                        Some("damaging_entity") => {
                            quote! { Some(EnchantmentTarget::DamagingEntity) }
                        }
                        Some("victim") => quote! { Some(EnchantmentTarget::Victim) },
                        _ => quote! { None },
                    };
                    let affected = match item.get("affected").and_then(|e| e.as_str()) {
                        Some("attacker") => quote! { Some(EnchantmentTarget::Attacker) },
                        Some("damaging_entity") => {
                            quote! { Some(EnchantmentTarget::DamagingEntity) }
                        }
                        Some("victim") => quote! { Some(EnchantmentTarget::Victim) },
                        _ => quote! { None },
                    };
                    let requirements = parse_requirements(item, generator);
                    quote! {
                        TargetedConditionalEffect {
                            enchanted: #enchanted,
                            affected: #affected,
                            effect: #eff_tokens,
                            requirements: #requirements,
                        }
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    quote! { &[#(#effects),*] }
}

fn parse_block_state(v: &serde_json::Value) -> TokenStream {
    let state_val = if let Some(state) = v.get("state") {
        state
    } else {
        v
    };
    let name = state_val
        .get("id")
        .or_else(|| state_val.get("Name"))
        .and_then(|n| n.as_str())
        .unwrap_or("minecraft:air");
    let name_stripped = name.strip_prefix("minecraft:").unwrap_or(name);
    let block_ident = format_ident!("{}", name_stripped.to_shouty_snake_case());
    quote! {
        crate::Block::#block_ident.default_state
    }
}

fn parse_offset(v: &serde_json::Value) -> TokenStream {
    let component = |index: usize| v["offset"][index].as_i64().unwrap_or(0) as i32;
    let (x, y, z) = (component(0), component(1), component(2));
    quote! { puffkin_util::math::vector3::Vector3::new(#x, #y, #z) }
}

/// A `HolderSet`: a tag stays a tag, so data packs that change it reach the enchantment.
fn parse_holder_set(
    v: &serde_json::Value,
    registry: &str,
    id: impl Fn(Ident) -> TokenStream,
) -> TokenStream {
    let names = match v {
        serde_json::Value::Array(names) => names.as_slice(),
        name => std::slice::from_ref(name),
    };
    if let [serde_json::Value::String(name)] = names
        && let Some(tag) = name.strip_prefix('#')
    {
        let registry = format_ident!("{registry}");
        let tag = format_ident!("{}", tag.replace([':', '/', '-'], "_").to_uppercase());
        return quote! { crate::loaded_tags::HolderSet::Tag(&crate::tag::#registry::#tag) };
    }
    let ids = names.iter().map(|name| {
        let name = name.as_str().unwrap();
        let name = name.strip_prefix("minecraft:").unwrap_or(name);
        id(format_ident!("{}", name.to_shouty_snake_case()))
    });
    quote! { crate::loaded_tags::HolderSet::Direct(&[#(#ids),*]) }
}

fn parse_block_set(v: &serde_json::Value) -> TokenStream {
    parse_holder_set(v, "Block", |name| {
        quote! { crate::BlockId::#name.as_u16() }
    })
}

fn parse_optional_block_predicate(v: Option<&serde_json::Value>) -> TokenStream {
    v.map_or_else(
        || quote! { None },
        |v| {
            let predicate = parse_block_predicate(v);
            quote! { Some(#predicate) }
        },
    )
}

fn parse_block_predicate(v: &serde_json::Value) -> TokenStream {
    let offset = parse_offset(v);
    match v["type"].as_str().unwrap_or_default() {
        "minecraft:matching_block_tag" => {
            let tag = parse_block_set(&format!("#{}", v["tag"].as_str().unwrap()).into());
            quote! { EffectBlockPredicate::MatchingBlockTag { offset: #offset, tag: #tag } }
        }
        "minecraft:matching_blocks" => {
            let blocks = parse_block_set(&v["blocks"]);
            quote! { EffectBlockPredicate::MatchingBlocks { offset: #offset, blocks: #blocks } }
        }
        "minecraft:matching_fluids" => {
            let fluids = parse_holder_set(&v["fluids"], "Fluid", |name| {
                quote! { crate::fluid::Fluid::#name.id }
            });
            let source_only = v["state"]["source"] == "true";
            quote! {
                EffectBlockPredicate::MatchingFluids {
                    offset: #offset,
                    fluids: #fluids,
                    source_only: #source_only,
                }
            }
        }
        "minecraft:unobstructed" => {
            quote! { EffectBlockPredicate::Unobstructed { offset: #offset } }
        }
        "minecraft:all_of" => {
            let predicates = v["predicates"].as_array().unwrap();
            let predicates = predicates.iter().map(parse_block_predicate);
            quote! { EffectBlockPredicate::AllOf { predicates: &[#(#predicates),*] } }
        }
        other => panic!("unsupported block predicate {other:?}"),
    }
}

fn parse_optional_value_effect(val: Option<&serde_json::Value>) -> TokenStream {
    if let Some(v) = val {
        let eff = v.get("effect").unwrap_or(v);
        let eff_tokens = parse_value_effect(eff);
        quote! { Some(#eff_tokens) }
    } else {
        quote! { None }
    }
}

/// Generates the built-in enchantments.
pub fn build() -> TokenStream {
    let dir = std::path::Path::new("../../assets/datapack/data/minecraft/enchantment");
    let mut enchantments: BTreeMap<String, Enchantment> = BTreeMap::new();
    let mut entries: Vec<_> = fs::read_dir(dir)
        .expect("Missing enchantment directory")
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|ext| ext == "json"))
        .collect();
    entries.sort_by_key(|e| e.path());

    for (i, entry) in entries.iter().enumerate() {
        let stem = entry
            .path()
            .file_stem()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let key = format!("minecraft:{stem}");
        let content = fs::read_to_string(entry.path()).expect("Failed to read enchantment file");
        let mut enc: Enchantment =
            serde_json::from_str(&content).expect("Failed to parse enchantment JSON");
        enc.id = i as u8;
        enchantments.insert(key, enc);
    }

    let mut variants = TokenStream::new();
    let mut all_variants = TokenStream::new();
    let mut requirements_generator = LootConditionGenerator::default();

    for (name, enchantment) in enchantments {
        let id = enchantment.id;
        let raw_name = name.strip_prefix("minecraft:").unwrap();
        let format_name = format_ident!("{}", raw_name.to_shouty_snake_case());
        all_variants.extend(quote! { &Self::#format_name, });
        let anvil_cost = enchantment.anvil_cost;
        let supported_items = format_ident!(
            "{}",
            enchantment
                .supported_items
                .strip_prefix("#")
                .unwrap()
                .replace([':', '/'], "_")
                .to_uppercase()
        );
        let max_level = enchantment.max_level;
        let weight = enchantment.weight;
        let min_cost_base = enchantment.min_cost.base;
        let min_cost_per_level = enchantment.min_cost.per_level_above_first;
        let max_cost_base = enchantment.max_cost.base;
        let max_cost_per_level = enchantment.max_cost.per_level_above_first;

        let slots = enchantment.slots;
        let slots = slots.iter().map(AttributeModifierSlot::to_tokens);
        let Translate {
            translate,
            bedrock_translate: _,
            with: _,
        } = &*enchantment.description.0.content
        else {
            panic!()
        };
        let translate = translate.to_string();

        let effects_map = enchantment.effects;
        let projectile_spawned = parse_conditional_entity_effects(
            effects_map.get("minecraft:projectile_spawned"),
            &mut requirements_generator,
        );
        let post_attack = parse_targeted_conditional_entity_effects(
            effects_map.get("minecraft:post_attack"),
            &mut requirements_generator,
        );
        let post_piercing_attack = parse_conditional_entity_effects(
            effects_map.get("minecraft:post_piercing_attack"),
            &mut requirements_generator,
        );
        let projectile_count = parse_conditional_value_effects(
            effects_map.get("minecraft:projectile_count"),
            &mut requirements_generator,
        );
        let projectile_spread = parse_conditional_value_effects(
            effects_map.get("minecraft:projectile_spread"),
            &mut requirements_generator,
        );
        let projectile_piercing = parse_conditional_value_effects(
            effects_map.get("minecraft:projectile_piercing"),
            &mut requirements_generator,
        );
        let ammo_use = parse_conditional_value_effects(
            effects_map.get("minecraft:ammo_use"),
            &mut requirements_generator,
        );
        let damage = parse_conditional_value_effects(
            effects_map.get("minecraft:damage"),
            &mut requirements_generator,
        );
        let knockback = parse_conditional_value_effects(
            effects_map.get("minecraft:knockback"),
            &mut requirements_generator,
        );
        let armor_effectiveness = parse_conditional_value_effects(
            effects_map.get("minecraft:armor_effectiveness"),
            &mut requirements_generator,
        );
        let damage_protection = parse_conditional_value_effects(
            effects_map.get("minecraft:damage_protection"),
            &mut requirements_generator,
        );
        let damage_immunity = parse_conditional_effects(
            effects_map.get("minecraft:damage_immunity"),
            &mut requirements_generator,
            |_| quote! { DamageImmunity {} },
        );
        let hit_block = parse_conditional_entity_effects(
            effects_map.get("minecraft:hit_block"),
            &mut requirements_generator,
        );
        let item_damage = parse_conditional_value_effects(
            effects_map.get("minecraft:item_damage"),
            &mut requirements_generator,
        );
        let equipment_drops = parse_targeted_conditional_value_effects(
            effects_map.get("minecraft:equipment_drops"),
            &mut requirements_generator,
        );
        let fishing_time_reduction = parse_conditional_value_effects(
            effects_map.get("minecraft:fishing_time_reduction"),
            &mut requirements_generator,
        );
        let fishing_luck_bonus = parse_conditional_value_effects(
            effects_map.get("minecraft:fishing_luck_bonus"),
            &mut requirements_generator,
        );
        let block_experience = parse_conditional_value_effects(
            effects_map.get("minecraft:block_experience"),
            &mut requirements_generator,
        );
        let mob_experience = parse_conditional_value_effects(
            effects_map.get("minecraft:mob_experience"),
            &mut requirements_generator,
        );
        let repair_with_xp = parse_conditional_value_effects(
            effects_map.get("minecraft:repair_with_xp"),
            &mut requirements_generator,
        );
        let smash_damage_per_fallen_block = parse_conditional_value_effects(
            effects_map.get("minecraft:smash_damage_per_fallen_block"),
            &mut requirements_generator,
        );
        let trident_return_acceleration = parse_conditional_value_effects(
            effects_map.get("minecraft:trident_return_acceleration"),
            &mut requirements_generator,
        );
        let trident_spin_attack_strength =
            parse_optional_value_effect(effects_map.get("minecraft:trident_spin_attack_strength"));
        let crossbow_charge_time =
            parse_optional_value_effect(effects_map.get("minecraft:crossbow_charge_time"));
        let location_changed = parse_conditional_entity_effects(
            effects_map.get("minecraft:location_changed"),
            &mut requirements_generator,
        );
        let tick = parse_conditional_entity_effects(
            effects_map.get("minecraft:tick"),
            &mut requirements_generator,
        );
        let attributes = parse_attribute_effects(effects_map.get("minecraft:attributes"));
        let prevent_armor_change = effects_map.contains_key("minecraft:prevent_armor_change");
        let prevent_equipment_drop = effects_map.contains_key("minecraft:prevent_equipment_drop");

        let effects_tokens = quote! {
            EnchantmentEffects {
                projectile_spawned: #projectile_spawned,
                post_attack: #post_attack,
                post_piercing_attack: #post_piercing_attack,
                projectile_count: #projectile_count,
                projectile_spread: #projectile_spread,
                projectile_piercing: #projectile_piercing,
                ammo_use: #ammo_use,
                damage: #damage,
                knockback: #knockback,
                armor_effectiveness: #armor_effectiveness,
                damage_protection: #damage_protection,
                damage_immunity: #damage_immunity,
                hit_block: #hit_block,
                item_damage: #item_damage,
                equipment_drops: #equipment_drops,
                fishing_time_reduction: #fishing_time_reduction,
                fishing_luck_bonus: #fishing_luck_bonus,
                block_experience: #block_experience,
                mob_experience: #mob_experience,
                repair_with_xp: #repair_with_xp,
                smash_damage_per_fallen_block: #smash_damage_per_fallen_block,
                trident_return_acceleration: #trident_return_acceleration,
                trident_spin_attack_strength: #trident_spin_attack_strength,
                crossbow_charge_time: #crossbow_charge_time,
                location_changed: #location_changed,
                tick: #tick,
                attributes: #attributes,
                prevent_armor_change: #prevent_armor_change,
                prevent_equipment_drop: #prevent_equipment_drop,
            }
        };

        let primary_items = if let Some(primary) = &enchantment.primary_items {
            let ident = format_ident!(
                "{}",
                primary
                    .strip_prefix("#")
                    .unwrap()
                    .replace([':', '/'], "_")
                    .to_uppercase()
            );
            quote! { Some(HolderSet::Tag(&ItemTag::#ident)) }
        } else {
            quote! { None }
        };

        if let Some(exclusive_set) = &enchantment.exclusive_set {
            let exclusive_set = format_ident!(
                "{}",
                exclusive_set
                    .strip_prefix("#")
                    .unwrap()
                    .replace([':', '/'], "_")
                    .to_uppercase()
            );
            variants.extend([quote! {
                pub const #format_name: Self = Self {
                    id: #id,
                    name: #name,
                    registry_key: #raw_name,
                    description: EnchantmentDescription::Translate(#translate),
                    anvil_cost: #anvil_cost,
                    supported_items: HolderSet::Tag(&ItemTag::#supported_items),
                    primary_items: #primary_items,
                    exclusive_set: Some(HolderSet::Tag(&EnchantmentTag::#exclusive_set)),
                    max_level: #max_level,
                    slots: &[#(#slots),*],
                    weight: #weight,
                    min_cost: Cost {
                        base: #min_cost_base,
                        per_level_above_first: #min_cost_per_level,
                    },
                    max_cost: Cost {
                        base: #max_cost_base,
                        per_level_above_first: #max_cost_per_level,
                    },
                    effects: #effects_tokens,
                };
            }]);
        } else {
            variants.extend([quote! {
                pub const #format_name: Self = Self {
                    id: #id,
                    name: #name,
                    description: EnchantmentDescription::Translate(#translate),
                    registry_key: #raw_name,
                    anvil_cost: #anvil_cost,
                    supported_items: HolderSet::Tag(&ItemTag::#supported_items),
                    primary_items: #primary_items,
                    exclusive_set: None,
                    max_level: #max_level,
                    slots: &[#(#slots),*],
                    weight: #weight,
                    min_cost: Cost {
                        base: #min_cost_base,
                        per_level_above_first: #min_cost_per_level,
                    },
                    max_cost: Cost {
                        base: #max_cost_base,
                        per_level_above_first: #max_cost_per_level,
                    },
                    effects: #effects_tokens,
                };
            }]);
        }
    }

    let requirements_predicates = requirements_generator.predicates;

    quote! {
        pub use crate::enchantment_definition::*;

        use crate::attributes::Attributes;
        use crate::data_component_impl::Operation;
        use crate::loaded_tags::HolderSet;
        use crate::tag::Enchantment as EnchantmentTag;
        use crate::tag::Item as ItemTag;
        use puffkin_util::loot_table::{LootCondition, LootEntityTarget, LootPredicateValue};

        #requirements_predicates

        impl Enchantment {
            /// Those the server knows without data packs, by id. [`Self::all`] has the rest too.
            pub const BUILT_IN: &'static [&'static Self] = &[#all_variants];

            #variants
        }
    }
}
