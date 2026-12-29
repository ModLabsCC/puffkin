//! Reads the features that data packs bring, with the checks of vanilla's codecs.

mod carver;
mod features;
mod placement;
mod providers;
mod tree;
pub mod value;

#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::collections::HashMap;

use puffkin_data::configured_feature::ConfiguredFeature as ConfiguredFeatureId;
use puffkin_data::placed_feature::PlacedFeature as PlacedFeatureId;
use serde_json::Value;

pub use self::carver::carver;
use self::value::{Fields, Read, list, one_or_more, unknown};
use super::placed_features::{Feature, PlacedFeature, PlacedFeatureWrapper};

/// Reads features that may use what else the data packs define.
pub struct FeatureReader<'a> {
    /// `worldgen/block_state_provider` of the data packs, by full name.
    block_state_providers: &'a HashMap<String, Value>,
    /// The ids of the biomes that data packs define, by full name.
    biome_ids: &'a HashMap<String, u8>,
    /// The named providers that are being read, to notice one that uses itself.
    open_providers: RefCell<Vec<String>>,
}

impl<'a> FeatureReader<'a> {
    #[must_use]
    pub const fn new(
        block_state_providers: &'a HashMap<String, Value>,
        biome_ids: &'a HashMap<String, u8>,
    ) -> Self {
        Self {
            block_state_providers,
            biome_ids,
            open_providers: RefCell::new(Vec::new()),
        }
    }

    /// Vanilla's `PlacedFeature.DIRECT_CODEC`.
    pub fn placed_feature(&self, value: &Value) -> Read<PlacedFeature> {
        let fields = Fields::of(value)?;
        Ok(PlacedFeature {
            feature: fields.required("feature", |feature| self.feature(feature))?,
            placement: fields.required("placement", |placement| {
                list(placement, |modifier| self.placement_modifier(modifier))
            })?,
        })
    }

    fn feature(&self, value: &Value) -> Read<Feature> {
        let Some(name) = value.as_str() else {
            return self
                .configured_feature(value)
                .map(|feature| Feature::Inlined(Box::new(feature)));
        };
        ConfiguredFeatureId::from_name(name)
            .map_or_else(|| unknown("feature", name), |id| Ok(Feature::Named(id)))
    }

    /// Vanilla's `PlacedFeature.CODEC`: a name or the whole feature.
    pub fn placed_feature_reference(&self, value: &Value) -> Read<PlacedFeatureWrapper> {
        let Some(name) = value.as_str() else {
            return self.placed_feature(value).map(PlacedFeatureWrapper::Direct);
        };
        if name.starts_with('#') {
            return Err(format!("tags of placed features don't work yet: {name}"));
        }
        PlacedFeatureId::from_name(name).map_or_else(
            || unknown("placed feature", name),
            |id| Ok(PlacedFeatureWrapper::Named(id)),
        )
    }

    /// Vanilla's `PlacedFeature.LIST_CODEC`, except for tags.
    fn placed_feature_references(&self, value: &Value) -> Read<Vec<PlacedFeatureWrapper>> {
        one_or_more(value, |feature| self.placed_feature_reference(feature))
    }

    fn non_empty_features(&self, value: &Value) -> Read<Vec<PlacedFeatureWrapper>> {
        let features = self.placed_feature_references(value)?;
        if features.is_empty() {
            return Err("must not be empty".into());
        }
        Ok(features)
    }
}

/// `name` with `minecraft:` if it has no namespace.
fn full_name(name: &str) -> String {
    if name.contains(':') {
        name.to_owned()
    } else {
        format!("minecraft:{name}")
    }
}
