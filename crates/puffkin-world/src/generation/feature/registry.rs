use std::collections::HashMap;
use std::hash::Hash;
use std::ops::Index;
use std::sync::{Arc, LazyLock};

use arc_swap::ArcSwapOption;

/// The built-in features and those of the data packs, which replace built-in ones.
pub struct FeatureRegistry<K: 'static, F: 'static> {
    built_in: LazyLock<HashMap<K, F>>,
    of_packs: ArcSwapOption<&'static HashMap<K, F>>,
}

impl<K: Eq + Hash, F> FeatureRegistry<K, F> {
    pub(super) const fn new(built_in: fn() -> HashMap<K, F>) -> Self {
        Self {
            built_in: LazyLock::new(built_in),
            of_packs: ArcSwapOption::const_empty(),
        }
    }

    #[must_use]
    pub fn get(&'static self, key: &K) -> Option<&'static F> {
        let of_packs = self.of_packs.load().as_deref().copied();
        of_packs
            .and_then(|features| features.get(key))
            .or_else(|| self.built_in.get(key))
    }

    /// Replaces the features of the data packs. The old ones stay in memory, since worlds may
    /// still use them, so only do this when the server starts.
    pub fn load(&self, of_packs: HashMap<K, F>) {
        self.of_packs
            .store(Some(Arc::new(Box::leak(Box::new(of_packs)))));
    }
}

impl<K: Eq + Hash, F> Index<&K> for FeatureRegistry<K, F> {
    type Output = F;

    /// A built-in feature.
    fn index(&self, key: &K) -> &F {
        &self.built_in[key]
    }
}
