//! The damage types in use: the built-in ones, and those of the last data pack load.

use std::collections::BTreeMap;
use std::sync::Arc;

use arc_swap::ArcSwapOption;

use crate::damage::DamageType;
use crate::data_component_impl::IDSetContent;

/// By full name.
static LOADED: ArcSwapOption<BTreeMap<String, &'static DamageType>> = ArcSwapOption::const_empty();

/// Puts the damage types of a load in use, by full name.
pub fn load(types: impl IntoIterator<Item = (String, DamageType)>) {
    let types = types
        .into_iter()
        .map(|(name, damage_type)| (name, &*Box::leak(Box::new(damage_type))))
        .collect();
    LOADED.store(Some(Arc::new(types)));
}

/// By name, with or without `minecraft:`.
#[must_use]
pub fn from_name(name: &str) -> Option<&'static DamageType> {
    let loaded = LOADED.load();
    let find = |name: &str| loaded.as_deref()?.get(name).copied();
    if name.contains(':') {
        find(name)
    } else {
        find(&format!("minecraft:{name}"))
    }
    .or_else(|| DamageType::from_str(name))
}

/// The full names of the loaded ones, in order.
#[must_use]
pub fn names() -> Vec<String> {
    LOADED
        .load()
        .as_deref()
        .map(|types| types.keys().cloned().collect())
        .unwrap_or_default()
}
