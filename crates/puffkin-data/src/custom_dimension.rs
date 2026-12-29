//! Dimensions and dimension types that data packs and plugins add.

use std::collections::HashMap;
use std::sync::{LazyLock, PoisonError, RwLock};

use crate::dimension::{Dimension, Skybox};

#[derive(Default)]
struct Dimensions {
    by_name: HashMap<&'static str, &'static Dimension>,
    /// By their id. Empty until data packs are loaded.
    types: Vec<&'static Dimension>,
}

static DIMENSIONS: LazyLock<RwLock<Dimensions>> = LazyLock::new(RwLock::default);

/// The dimension [`define`]d under this name last.
#[must_use]
pub fn get(name: &str) -> Option<&'static Dimension> {
    let dimensions = DIMENSIONS.read().unwrap_or_else(PoisonError::into_inner);
    dimensions.by_name.get(name).copied()
}

/// The dimension `name` with the values of `dimension_type`. [`Dimension::from_name`] finds one
/// with a new name from then on.
pub fn define(name: &str, dimension_type: &Dimension) -> Dimension {
    let with_name = |minecraft_name| Dimension {
        minecraft_name,
        ..dimension_type.clone()
    };
    if let Some(built_in) = Dimension::built_in(name) {
        return with_name(built_in.minecraft_name);
    }
    let mut dimensions = DIMENSIONS.write().unwrap_or_else(PoisonError::into_inner);
    let known = dimensions.by_name.get(name).copied();
    let name = known.map_or_else(|| &*Box::leak(name.into()), |known| known.minecraft_name);
    let dimension = with_name(name);
    if known.is_none_or(|known| !known.has_type_of(&dimension)) {
        let known: &'static Dimension = Box::leak(Box::new(dimension.clone()));
        dimensions.by_name.insert(name, known);
    }
    dimension
}

/// All types in the order of their ids.
#[must_use]
pub fn types() -> Vec<&'static Dimension> {
    let dimensions = DIMENSIONS.read().unwrap_or_else(PoisonError::into_inner);
    if dimensions.types.is_empty() {
        return Dimension::BUILT_IN.to_vec();
    }
    dimensions.types.clone()
}

/// Replaces all types, in the order of their ids. The server does this until it opens a world.
pub fn set_types(types: impl IntoIterator<Item = Dimension>) {
    let mut dimensions = DIMENSIONS.write().unwrap_or_else(PoisonError::into_inner);
    let types = types.into_iter();
    dimensions.types = types.map(|new| &*Box::leak(Box::new(new))).collect();
}

impl Dimension {
    /// The type with this id in the registry that clients get.
    #[must_use]
    pub fn from_type_id(id: u16) -> Option<&'static Self> {
        let id = usize::from(id);
        let dimensions = DIMENSIONS.read().unwrap_or_else(PoisonError::into_inner);
        let known = dimensions.types.get(id).copied();
        known.or_else(|| Self::BUILT_IN.get(id).copied())
    }

    /// The dimension that a Bedrock client shows. It only knows the vanilla ones.
    #[must_use]
    pub const fn bedrock_id(&self) -> i32 {
        match self.skybox {
            Skybox::Overworld => 0,
            Skybox::None => 1,
            Skybox::End => 2,
        }
    }

    /// Whether both have the same type with the same height.
    fn has_type_of(&self, other: &Self) -> bool {
        self.type_id == other.type_id
            && self.type_name == other.type_name
            && self.min_y == other.min_y
            && self.height == other.height
    }
}
