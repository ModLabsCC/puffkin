use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use heck::ToShoutySnakeCase;
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use serde::Deserialize;

const DEFAULT_NAMESPACE: &str = "minecraft";

#[derive(Deserialize, Debug)]
struct RawProvider {
    #[serde(rename = "type")]
    provider_type: String,
    #[serde(default)]
    enchantment: Option<String>,
    #[serde(default)]
    level: Option<serde_json::Value>,
    #[serde(default)]
    enchantments: Option<serde_json::Value>,
    #[serde(default)]
    min_cost: Option<i32>,
    #[serde(default)]
    max_cost_span: Option<i32>,
    #[serde(default)]
    cost: Option<serde_json::Value>,
}

struct ProviderEntry {
    qualified: String,
    bare: String,
    const_name: String,
    rel_path: String,
    kind_tokens: TokenStream,
}

pub fn build() -> TokenStream {
    let provider_dir = Path::new("../../assets/datapack/data/minecraft/enchantment_provider");

    let mut raw_files: BTreeMap<String, (String, String, String)> = BTreeMap::new();
    if provider_dir.is_dir() {
        scan_dir(provider_dir, "", &mut raw_files);
    }

    let mut entries: Vec<ProviderEntry> = Vec::new();

    for (qualified, (bare, const_name, rel_path)) in raw_files {
        // Read and parse JSON
        let full_path = Path::new("../../assets/datapack/data/minecraft/enchantment_provider")
            .join(format!("{bare}.json"));
        let content = fs::read_to_string(&full_path).unwrap_or_else(|e| {
            panic!(
                "failed to read enchantment provider file {}: {}",
                full_path.display(),
                e
            )
        });
        let raw: RawProvider = serde_json::from_str(&content).unwrap_or_else(|e| {
            panic!(
                "failed to parse enchantment provider JSON {}: {}",
                full_path.display(),
                e
            )
        });

        let kind_tokens = match raw.provider_type.as_str() {
            "minecraft:single" | "single" => {
                let enc_str = raw
                    .enchantment
                    .expect("single provider requires enchantment");
                let enc_bare = enc_str.strip_prefix("minecraft:").unwrap_or(&enc_str);
                let enc_ident = format_ident!("{}", enc_bare.to_shouty_snake_case());
                let level = match raw.level {
                    Some(serde_json::Value::Number(n)) => n.as_i64().unwrap_or(1) as i32,
                    _ => 1,
                };
                quote! {
                    EnchantmentProviderKind::Single {
                        enchantment: &Enchantment::#enc_ident,
                        level: #level,
                    }
                }
            }
            "minecraft:by_cost_with_difficulty" | "by_cost_with_difficulty" => {
                let enchantments = enchantment_holder_set(raw.enchantments.as_ref());
                let min_cost = raw.min_cost.unwrap_or(5);
                let max_cost_span = raw.max_cost_span.unwrap_or(17);
                quote! {
                    EnchantmentProviderKind::ByCostWithDifficulty {
                        enchantments: #enchantments,
                        min_cost: #min_cost,
                        max_cost_span: #max_cost_span,
                    }
                }
            }
            "minecraft:by_cost" | "by_cost" => {
                let enchantments = enchantment_holder_set(raw.enchantments.as_ref());
                let cost = match raw.cost {
                    Some(serde_json::Value::Number(n)) => n.as_i64().unwrap_or(1) as i32,
                    _ => 1,
                };
                quote! {
                    EnchantmentProviderKind::ByCost {
                        enchantments: #enchantments,
                        cost: #cost,
                    }
                }
            }
            other => panic!("unknown enchantment provider type: {other}"),
        };

        entries.push(ProviderEntry {
            qualified,
            bare,
            const_name,
            rel_path,
            kind_tokens,
        });
    }

    let mut const_decls = Vec::new();
    let mut from_name_arms = Vec::new();
    let mut raw_json_arms = Vec::new();
    let mut all_const_idents = Vec::new();
    let mut all_qualified_names = Vec::new();

    for entry in &entries {
        let const_ident = format_ident!("{}", entry.const_name);
        let qualified = &entry.qualified;
        let bare = &entry.bare;
        let rel_path = &entry.rel_path;
        let kind_tokens = &entry.kind_tokens;

        const_decls.push(quote! {
            pub const #const_ident: Self = Self {
                name: #qualified,
                kind: #kind_tokens,
            };
        });

        from_name_arms.push(quote! {
            #qualified | #bare => Some(&Self::#const_ident),
        });

        raw_json_arms.push(quote! {
            #qualified | #bare => Some(include_str!(#rel_path)),
        });

        all_const_idents.push(quote! { Self::#const_ident });
        all_qualified_names.push(quote! { #qualified });
    }

    quote! {
        use puffkin_util::random::RandomSource;
        use crate::data_component_impl::EnchantableImpl;
        use crate::enchantment::Enchantment;
        use crate::item_stack::ItemStack;

        #[derive(Clone, Copy, PartialEq)]
        pub enum EnchantmentProviderKind {
            Single {
                enchantment: &'static Enchantment,
                level: i32,
            },
            ByCostWithDifficulty {
                enchantments: crate::loaded_tags::HolderSet,
                min_cost: i32,
                max_cost_span: i32,
            },
            ByCost {
                enchantments: crate::loaded_tags::HolderSet,
                cost: i32,
            },
        }

        impl core::fmt::Debug for EnchantmentProviderKind {
            fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                match self {
                    Self::Single { enchantment, level } => f
                        .debug_struct("Single")
                        .field("enchantment", &enchantment.registry_key)
                        .field("level", level)
                        .finish(),
                    Self::ByCostWithDifficulty {
                        enchantments,
                        min_cost,
                        max_cost_span,
                    } => {
                        let keys: Vec<&str> = Enchantment::members(*enchantments).iter().map(|e| e.registry_key).collect();
                        f.debug_struct("ByCostWithDifficulty")
                            .field("enchantments", &keys)
                            .field("min_cost", min_cost)
                            .field("max_cost_span", max_cost_span)
                            .finish()
                    }
                    Self::ByCost {
                        enchantments,
                        cost,
                    } => {
                        let keys: Vec<&str> = Enchantment::members(*enchantments).iter().map(|e| e.registry_key).collect();
                        f.debug_struct("ByCost")
                            .field("enchantments", &keys)
                            .field("cost", cost)
                            .finish()
                    }
                }
            }
        }

        #[derive(Clone, Copy, PartialEq)]
        pub struct EnchantmentProvider {
            pub name: &'static str,
            pub kind: EnchantmentProviderKind,
        }

        impl core::fmt::Debug for EnchantmentProvider {
            fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                f.debug_struct("EnchantmentProvider")
                    .field("name", &self.name)
                    .field("kind", &self.kind)
                    .finish()
            }
        }

        impl EnchantmentProvider {
            #( #const_decls )*

            pub const ALL: &'static [Self] = &[
                #( #all_const_idents ),*
            ];

            #[must_use]
            pub const fn name(&self) -> &'static str {
                self.name
            }

            #[must_use]
            pub const fn kind(&self) -> &EnchantmentProviderKind {
                &self.kind
            }

            #[allow(clippy::too_many_lines)]
            #[allow(clippy::match_same_arms)]
            #[must_use]
            pub fn from_name(name: &str) -> Option<&'static Self> {
                match name {
                    #( #from_name_arms )*
                    _ => None,
                }
            }

            #[allow(clippy::too_many_lines)]
            #[allow(clippy::match_same_arms)]
            #[must_use]
            pub fn get_raw_json(name: &str) -> Option<&'static str> {
                match name {
                    #( #raw_json_arms )*
                    _ => None,
                }
            }

            #[must_use]
            pub const fn all() -> &'static [Self] {
                Self::ALL
            }

            #[must_use]
            pub const fn all_provider_names() -> &'static [&'static str] {
                &[
                    #( #all_qualified_names ),*
                ]
            }

            /// Vanilla `EnchantmentProvider.enchant`: the enchantments for `stack` and their levels.
            #[must_use]
            pub fn select_enchantments(
                &self,
                stack: &ItemStack,
                special_multiplier: f32,
                random: &RandomSource,
            ) -> Vec<(&'static Enchantment, i32)> {
                let (enchantments, cost) = match &self.kind {
                    EnchantmentProviderKind::Single { enchantment, level } => {
                        return vec![(*enchantment, *level)];
                    }
                    EnchantmentProviderKind::ByCostWithDifficulty {
                        enchantments,
                        min_cost,
                        max_cost_span,
                    } => {
                        let span = (special_multiplier * *max_cost_span as f32) as i32;
                        (*enchantments, random.next_inbetween_i32(*min_cost, *min_cost + span))
                    }
                    EnchantmentProviderKind::ByCost {
                        enchantments,
                        cost,
                    } => (*enchantments, *cost),
                };
                let Some(enchantable) = stack.get_data_component::<EnchantableImpl>() else {
                    return Vec::new();
                };
                Enchantment::select(
                    &mut &*random,
                    stack.item,
                    enchantable.value,
                    cost,
                    &Enchantment::members(enchantments),
                )
            }

            /// Evaluates and applies the enchantments directly to an `ItemStack`.
            pub fn apply_to_stack(
                &self,
                stack: &mut ItemStack,
                special_multiplier: f32,
                random: &RandomSource,
            ) {
                for (enchantment, level) in
                    self.select_enchantments(stack, special_multiplier, random)
                {
                    stack.enchant(enchantment, level);
                }
            }
        }

        #[cfg(test)]
        mod tests {
            use super::*;
            use crate::item::Item;

            #[test]
            fn all_providers_count() {
                assert!(EnchantmentProvider::ALL.len() >= 7);
            }

            #[test]
            fn lookup_by_name() {
                assert_eq!(
                    EnchantmentProvider::from_name("minecraft:mob_spawn_equipment"),
                    Some(&EnchantmentProvider::MOB_SPAWN_EQUIPMENT)
                );
                assert_eq!(
                    EnchantmentProvider::from_name("mob_spawn_equipment"),
                    Some(&EnchantmentProvider::MOB_SPAWN_EQUIPMENT)
                );
                assert_eq!(
                    EnchantmentProvider::from_name("enderman_loot_drop"),
                    Some(&EnchantmentProvider::ENDERMAN_LOOT_DROP)
                );
                assert_eq!(
                    EnchantmentProvider::from_name("raid/vindicator"),
                    Some(&EnchantmentProvider::RAID_VINDICATOR)
                );
                assert_eq!(
                    EnchantmentProvider::from_name("minecraft:raid/pillager_post_wave_5"),
                    Some(&EnchantmentProvider::RAID_PILLAGER_POST_WAVE_5)
                );
            }

            #[test]
            fn raw_json_retrieval() {
                assert!(EnchantmentProvider::get_raw_json("mob_spawn_equipment").is_some());
                assert!(EnchantmentProvider::get_raw_json("minecraft:enderman_loot_drop").is_some());
                assert!(EnchantmentProvider::get_raw_json("nonexistent").is_none());
            }

            #[test]
            fn single_enchantment_provider() {
                let stack = ItemStack::new(1, &Item::DIAMOND_SWORD);
                let encs = EnchantmentProvider::ENDERMAN_LOOT_DROP.select_enchantments(
                    &stack,
                    0.0,
                    &RandomSource::default(),
                );
                assert_eq!(encs.len(), 1);
                assert_eq!(encs[0].0.registry_key, "silk_touch");
                assert_eq!(encs[0].1, 1);
            }

            #[test]
            fn mob_spawn_equipment_application() {
                let mut stack = ItemStack::new(1, &Item::DIAMOND_SWORD);
                EnchantmentProvider::MOB_SPAWN_EQUIPMENT.apply_to_stack(
                    &mut stack,
                    1.0,
                    &RandomSource::default(),
                );
                assert!(stack.has_enchantments());
            }
        }
    }
}

fn scan_dir(dir: &Path, prefix: &str, registry: &mut BTreeMap<String, (String, String, String)>) {
    let mut entries = fs::read_dir(dir)
        .expect("read dir")
        .filter_map(Result::ok)
        .collect::<Vec<_>>();
    entries.sort_by_key(|e| e.file_name());

    for entry in entries {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();

        if path.is_dir() {
            let new_prefix = if prefix.is_empty() {
                name
            } else {
                format!("{prefix}/{name}")
            };
            scan_dir(&path, &new_prefix, registry);
            continue;
        }

        let Some(stem) = name.strip_suffix(".json") else {
            continue;
        };

        let id = if prefix.is_empty() {
            stem.to_string()
        } else {
            format!("{prefix}/{stem}")
        };

        let qualified = format!("{DEFAULT_NAMESPACE}:{id}");
        let bare = id.clone();
        let const_name = id.replace(['/', '-', '.'], "_").to_uppercase();

        let rel_to_repo = path.strip_prefix("../../").expect("strip ../../");
        let rel_path = format!(
            "../../../../{}",
            rel_to_repo.to_string_lossy().replace('\\', "/")
        );

        registry.insert(qualified, (bare, const_name, rel_path));
    }
}

/// An enchantment `HolderSet`: a tag stays a tag, so data packs that change it reach the provider.
fn enchantment_holder_set(val: Option<&serde_json::Value>) -> TokenStream {
    if let Some(tag) = val
        .and_then(serde_json::Value::as_str)
        .and_then(|s| s.strip_prefix('#'))
    {
        let ident = format_ident!("{}", tag.replace([':', '/'], "_").to_uppercase());
        return quote! { crate::loaded_tags::HolderSet::Tag(&crate::tag::Enchantment::#ident) };
    }
    let names: Vec<&str> = match val {
        Some(serde_json::Value::String(s)) => vec![s.as_str()],
        Some(serde_json::Value::Array(arr)) => {
            arr.iter().filter_map(serde_json::Value::as_str).collect()
        }
        _ => Vec::new(),
    };
    let ids = names.iter().map(|name| {
        let bare = name.strip_prefix("minecraft:").unwrap_or(name);
        let ident = format_ident!("{}", bare.to_shouty_snake_case());
        quote! { Enchantment::#ident.id as u16 }
    });
    quote! { crate::loaded_tags::HolderSet::Direct(&[ #( #ids ),* ]) }
}
