use std::sync::{Arc, LazyLock};

use arc_swap::{ArcSwap, Guard};
use puffkin_data::packet::CURRENT_MC_VERSION;
use puffkin_data::registry::Registry;

/// The registries that clients get during configuration, including datapack entries.
pub struct SyncedRegistries(Vec<Registry>);

static SERVER: LazyLock<ArcSwap<SyncedRegistries>> =
    LazyLock::new(|| ArcSwap::from_pointee(SyncedRegistries::vanilla()));

impl SyncedRegistries {
    #[must_use]
    pub const fn new(registries: Vec<Registry>) -> Self {
        Self(registries)
    }

    #[must_use]
    pub fn vanilla() -> Self {
        Self(Registry::get_synced(CURRENT_MC_VERSION))
    }

    /// The registries of this server. Their IDs stay the same once a client has them.
    #[must_use]
    pub fn server() -> Guard<Arc<Self>> {
        SERVER.load()
    }

    pub fn set_server(registries: Arc<Self>) {
        SERVER.store(registries);
    }

    #[must_use]
    pub fn registries(&self) -> &[Registry] {
        &self.0
    }

    fn registry(&self, id: &str) -> Option<&Registry> {
        self.0.iter().find(|registry| registry.registry_id == id)
    }

    #[must_use]
    pub fn entry_key(&self, registry: &str, id: i32) -> Option<&str> {
        let entries = &self.registry(registry)?.registry_entries;
        let entry = entries.get(usize::try_from(id).ok()?)?;
        Some(entry.entry_id.as_str())
    }

    /// The ID of an entry. Its key may leave out the `minecraft` namespace.
    #[must_use]
    pub fn entry_id(&self, registry: &str, key: &str) -> Option<i32> {
        let entries = &self.registry(registry)?.registry_entries;
        let index = entries.iter().position(|entry| {
            entry.entry_id == key || entry.entry_id.strip_prefix("minecraft:") == Some(key)
        })?;
        i32::try_from(index).ok()
    }
}
