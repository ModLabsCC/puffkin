//! Biomes that data packs and plugins add or replace.
//!
//! Chunks keep biomes by their raw id, one byte each. The order in which the registry of the
//! server got the added ones decides about their ids, so chunks on disk name them instead.

use std::collections::HashMap;
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, Ordering};
use std::sync::{LazyLock, PoisonError, RwLock};

use crate::biome::{Biome, SpawnCosts};
use crate::entity_type::EntityType;

/// How many biomes there can be, as chunks keep one byte for each.
pub const MAX_BIOMES: usize = u8::MAX as usize + 1;

/// The biomes that are not built in or differ from the built-in one, by their id. World
/// generation looks biomes up for every block, so this has no lock.
static LOADED: [AtomicPtr<Biome>; MAX_BIOMES] =
    [const { AtomicPtr::new(ptr::null_mut()) }; MAX_BIOMES];

/// The ids of the biomes that are not built in, by their full name.
static ADDED: LazyLock<RwLock<HashMap<&'static str, u8>>> = LazyLock::new(RwLock::default);

/// Whether a loaded biome has [`SpawnCosts`].
static HAS_SPAWN_COSTS: AtomicBool = AtomicBool::new(false);

static VERSION: AtomicU64 = AtomicU64::new(0);

/// Replaces all biomes that were loaded before. The server does this until it opens a world.
pub fn load(biomes: impl IntoIterator<Item = Biome>) {
    let mut added = ADDED.write().unwrap_or_else(PoisonError::into_inner);
    added.clear();
    HAS_SPAWN_COSTS.store(false, Ordering::Relaxed);
    for slot in &LOADED {
        slot.store(ptr::null_mut(), Ordering::Release);
    }
    for biome in biomes {
        insert(&mut added, biome);
    }
    VERSION.fetch_add(1, Ordering::Release);
}

/// Adds a biome or replaces the one with its id.
pub fn add(biome: Biome) {
    let mut added = ADDED.write().unwrap_or_else(PoisonError::into_inner);
    insert(&mut added, biome);
    VERSION.fetch_add(1, Ordering::Release);
}

/// The biome stays in memory for good, because chunks and plugins may still use a replaced one.
fn insert(added: &mut HashMap<&'static str, u8>, biome: Biome) {
    let biome: &'static Biome = Box::leak(Box::new(biome));
    added.retain(|_, id| *id != biome.id);
    if Biome::built_in(biome.id).is_none()
        && let Some(old_id) = added.insert(biome.registry_id, biome.id)
    {
        LOADED[usize::from(old_id)].store(ptr::null_mut(), Ordering::Release);
    }
    HAS_SPAWN_COSTS.fetch_or(!biome.spawn_costs.is_empty(), Ordering::Relaxed);
    let biome_ptr = ptr::from_ref(biome).cast_mut();
    LOADED[usize::from(biome.id)].store(biome_ptr, Ordering::Release);
}

/// Changes whenever a biome does.
#[must_use]
pub fn version() -> u64 {
    VERSION.load(Ordering::Acquire)
}

impl Biome {
    /// The biome with this raw id, as loaded.
    #[must_use]
    pub fn from_id(id: u8) -> Option<&'static Self> {
        let loaded = LOADED[usize::from(id)].load(Ordering::Acquire);
        // SAFETY: `insert` is the only one to store a pointer, always to a leaked biome that
        // nobody changes.
        unsafe { loaded.as_ref() }.or_else(|| Self::built_in(id))
    }

    /// The biome `name`, as loaded. The namespace can be left out for `minecraft`.
    #[must_use]
    pub fn from_name(name: &str) -> Option<&'static Self> {
        let path = name.strip_prefix("minecraft:").unwrap_or(name);
        if let Some(built_in) = Self::built_in_from_name(path) {
            return Self::from_id(built_in.id);
        }
        let added = ADDED.read().unwrap_or_else(PoisonError::into_inner);
        let id = if path.contains(':') {
            added.get(path)
        } else {
            added.get(format!("minecraft:{path}").as_str())
        };
        Self::from_id(id.copied()?)
    }

    /// All biomes, as loaded, in the order of their ids.
    pub fn all() -> impl Iterator<Item = &'static Self> {
        (0..=u8::MAX).filter_map(Self::from_id)
    }

    /// The biomes that are not built in, in the order of their ids.
    pub fn added() -> impl Iterator<Item = &'static Self> {
        Self::all().filter(|biome| !biome.is_built_in())
    }

    /// Whether vanilla has a biome with this name. Its content can still be from a data pack.
    #[must_use]
    pub const fn is_built_in(&self) -> bool {
        Self::built_in(self.id).is_some()
    }

    /// The name with its namespace.
    #[must_use]
    pub fn full_name(&self) -> String {
        if self.registry_id.contains(':') {
            self.registry_id.to_owned()
        } else {
            format!("minecraft:{}", self.registry_id)
        }
    }
}

impl SpawnCosts {
    /// Whether there can be a biome with costs for this mob.
    #[must_use]
    pub fn applies_to(entity_type: &EntityType) -> bool {
        Self::in_built_in_biomes(entity_type) || HAS_SPAWN_COSTS.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn added(id: u8, registry_id: &'static str) -> Biome {
        Biome {
            id,
            registry_id,
            ..Biome::PLAINS
        }
    }

    #[test]
    fn an_added_biome_is_found_until_another_one_takes_its_id() {
        add(added(200, "test:first"));
        assert_eq!(
            Biome::from_name("test:first").map(|biome| biome.id),
            Some(200)
        );
        assert_eq!(
            Biome::from_id(200).map(|biome| biome.registry_id),
            Some("test:first")
        );

        add(added(200, "test:second"));
        assert!(Biome::from_name("test:first").is_none());

        // The same biome with another id, as after a restart with other data packs.
        add(added(201, "test:second"));
        assert_eq!(
            Biome::from_name("test:second").map(|biome| biome.id),
            Some(201)
        );
        assert!(Biome::from_id(200).is_none());
    }

    #[test]
    fn names_work_with_and_without_the_vanilla_namespace() {
        add(added(210, "minecraft:my_biome"));
        for name in ["my_biome", "minecraft:my_biome"] {
            assert_eq!(Biome::from_name(name).map(|biome| biome.id), Some(210));
        }
        assert_eq!(Biome::from_name("desert"), Some(&Biome::DESERT));
        assert_eq!(Biome::from_name("minecraft:desert"), Some(&Biome::DESERT));
        assert_eq!(Biome::DESERT.full_name(), "minecraft:desert");
        assert_eq!(Biome::from_name("other:desert"), None);
    }
}
