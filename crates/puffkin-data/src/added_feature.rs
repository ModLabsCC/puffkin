//! Names of the features that data packs add to the built-in ones.

use std::collections::HashMap;
use std::sync::{LazyLock, PoisonError, RwLock};

pub static CONFIGURED: AddedFeatures = AddedFeatures::new();
pub static PLACED: AddedFeatures = AddedFeatures::new();

/// The names behind the ids in the variants `Added`. An id stays valid once it is given out.
pub struct AddedFeatures(LazyLock<RwLock<Names>>);

#[derive(Default)]
struct Names {
    /// By id, without `minecraft:`.
    names: Vec<&'static str>,
    ids: HashMap<&'static str, u16>,
}

impl AddedFeatures {
    /// The name of a feature that is written directly into another file.
    pub const UNNAMED: &'static str = "[unregistered]";

    const fn new() -> Self {
        Self(LazyLock::new(RwLock::default))
    }

    /// The id of `name`, new if it has none yet. `None` when there are no ids left.
    pub fn add(&self, name: &str) -> Option<u16> {
        let name = name.strip_prefix("minecraft:").unwrap_or(name);
        let mut names = self.0.write().unwrap_or_else(PoisonError::into_inner);
        if let Some(id) = names.ids.get(name) {
            return Some(*id);
        }
        let id = u16::try_from(names.names.len()).ok()?;
        let name = &*name.to_owned().leak();
        names.names.push(name);
        names.ids.insert(name, id);
        Some(id)
    }

    /// A new id for a feature without a name.
    pub fn add_unnamed(&self) -> Option<u16> {
        let mut names = self.0.write().unwrap_or_else(PoisonError::into_inner);
        let id = u16::try_from(names.names.len()).ok()?;
        names.names.push(Self::UNNAMED);
        Some(id)
    }

    pub(crate) fn id(&self, name: &str) -> Option<u16> {
        let names = self.0.read().unwrap_or_else(PoisonError::into_inner);
        names.ids.get(name).copied()
    }

    pub(crate) fn name(&self, id: u16) -> &'static str {
        let names = self.0.read().unwrap_or_else(PoisonError::into_inner);
        names
            .names
            .get(usize::from(id))
            .copied()
            .unwrap_or(Self::UNNAMED)
    }

    /// The names that data packs give.
    #[must_use]
    pub fn names(&self) -> Vec<&'static str> {
        let names = self.0.read().unwrap_or_else(PoisonError::into_inner);
        names.ids.keys().copied().collect()
    }
}
