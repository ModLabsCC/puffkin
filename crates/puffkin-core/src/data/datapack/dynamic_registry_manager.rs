use std::collections::HashMap;
use std::sync::RwLock;
use std::sync::atomic::{AtomicBool, Ordering};

use puffkin_data::biome::Biome;
use puffkin_data::custom_biome;
use puffkin_data::custom_dimension;
use puffkin_data::dimension::Dimension;
use puffkin_data::enchantment::Enchantment;
use puffkin_data::loaded_tags;
use puffkin_data::packet::CURRENT_MC_VERSION;
use puffkin_data::registry::{Registry, RegistryEntryData};
use puffkin_data::tag::RegistryKey;
use puffkin_nbt::Nbt;
use puffkin_nbt::compound::NbtCompound;
use puffkin_nbt::deserializer::{NbtReadHelperJava, NbtStreamReader};
use puffkin_util::version::JavaMinecraftVersion;

use super::biome_loader::{Worldgen, WorldgenDefinitions};
use super::dynamic_registry_loader::{for_clients, json_to_registry_nbt_bytes};
use super::{biome_loader, dimension_type, enchantment_loader};

/// The registry of the dialogs that clients can open by themselves.
pub const DIALOGS: &str = "minecraft:dialog";

/// Represents a single dynamic registry holding all its entries in canonical network order.
#[derive(Clone, Debug, Default)]
pub struct DynamicRegistry {
    pub registry_id: String,
    pub entries: Vec<RegistryEntryData>,
    pub id_to_index: HashMap<String, usize>,
}

impl DynamicRegistry {
    #[must_use]
    pub fn new(registry_id: String, entries: Vec<RegistryEntryData>) -> Self {
        let mut id_to_index = HashMap::with_capacity(entries.len() * 2);
        for (i, entry) in entries.iter().enumerate() {
            id_to_index.insert(entry.entry_id.clone(), i);
            if let Some(stripped) = entry.entry_id.strip_prefix("minecraft:") {
                id_to_index.insert(stripped.to_string(), i);
            } else if !entry.entry_id.contains(':') {
                id_to_index.insert(format!("minecraft:{}", entry.entry_id), i);
            }
        }
        Self {
            registry_id,
            entries,
            id_to_index,
        }
    }

    #[must_use]
    pub fn get_raw_id(&self, entry_id: &str) -> Option<u32> {
        if let Some(&idx) = self.id_to_index.get(entry_id) {
            return u32::try_from(idx).ok();
        }
        if let Some(stripped) = entry_id.strip_prefix("minecraft:") {
            if let Some(&idx) = self.id_to_index.get(stripped) {
                return u32::try_from(idx).ok();
            }
        } else if let Some(&idx) = self.id_to_index.get(&format!("minecraft:{entry_id}")) {
            return u32::try_from(idx).ok();
        }
        None
    }

    #[must_use]
    pub fn get_entry_id(&self, raw_id: u32) -> Option<&str> {
        self.entries
            .get(raw_id as usize)
            .map(|e| e.entry_id.as_str())
    }

    #[must_use]
    pub fn get_entry_data(&self, entry_id: &str) -> Option<&[u8]> {
        let idx = self.get_raw_id(entry_id)? as usize;
        self.entries.get(idx).and_then(|e| e.data.as_deref())
    }

    #[must_use]
    pub fn get_entry_data_by_raw_id(&self, raw_id: u32) -> Option<&[u8]> {
        self.entries
            .get(raw_id as usize)
            .and_then(|e| e.data.as_deref())
    }

    #[must_use]
    pub fn contains(&self, entry_id: &str) -> bool {
        if self.id_to_index.contains_key(entry_id) {
            return true;
        }
        entry_id.strip_prefix("minecraft:").map_or_else(
            || {
                self.id_to_index
                    .contains_key(&format!("minecraft:{entry_id}"))
            },
            |stripped| self.id_to_index.contains_key(stripped),
        )
    }

    /// Whether `entry` is in this registry. The order of its fields changes from one encoding to
    /// the next.
    fn has_same_entry(&self, entry: &RegistryEntryData) -> bool {
        let decode = |data: &[u8]| {
            let mut cursor = std::io::Cursor::new(data);
            let mut reader = NbtReadHelperJava::new(NbtStreamReader(&mut cursor));
            Nbt::read_unnamed(&mut reader).ok()
        };
        let known = self.get_entry_data(&entry.entry_id).and_then(decode);
        known.is_some() && known == entry.data.as_deref().and_then(decode)
    }

    #[must_use]
    pub const fn len(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// What the server itself uses of the entries.
#[derive(Default)]
pub(super) struct RegistryContents {
    pub enchantments: HashMap<String, serde_json::Value>,
    pub dimension_types: Vec<Dimension>,
    pub worldgen: WorldgenDefinitions,
}

#[derive(Debug, Default)]
struct DimensionTypes {
    /// Those of data packs, also in place of vanilla ones.
    by_name: HashMap<&'static str, Dimension>,
    /// Set once a world has one. The ids stay the same from then on.
    in_use: bool,
}

impl DimensionTypes {
    fn get(&self, name: &str) -> Option<&Dimension> {
        let known = self.by_name.get(name);
        known.or_else(|| Dimension::built_in(name))
    }

    /// Lets everything else find the types by their id.
    fn publish(&self, registry: &DynamicRegistry) {
        let names = registry.entries.iter().map(|entry| &entry.entry_id);
        custom_dimension::set_types(names.filter_map(|name| self.get(name).cloned()));
    }
}

/// Manages all dynamic registries (vanilla base registries and datapack additions/overrides).
/// Provides fast bidirectional lookup between resource IDs and raw network IDs.
#[derive(Debug)]
pub struct DynamicRegistryManager {
    // Lock order: `registries`, then `synced_order`, then `dimension_types`.
    registries: RwLock<HashMap<String, DynamicRegistry>>,
    synced_order: RwLock<Vec<String>>,
    dimension_types: RwLock<DimensionTypes>,
    /// Set on the first runtime registration, under the registry write lock.
    has_runtime_entries: AtomicBool,
    /// Set once any client received the registries. A client only gets them during
    /// configuration, so it would never learn about entries added later.
    sent_to_client: AtomicBool,
    base_registries: HashMap<String, DynamicRegistry>,
    base_synced_order: Vec<String>,
}

/// Why [`DynamicRegistryManager::register_entry`] refused an entry.
#[derive(Debug, PartialEq, Eq)]
pub enum RegisterEntryError {
    /// A client already received the registries.
    SentToClient,
    /// A new entry would get a raw ID above the limit.
    RawIdLimit,
    /// The entry can't be read, for this reason.
    InvalidEntry(String),
}

impl Default for DynamicRegistryManager {
    fn default() -> Self {
        Self::new(CURRENT_MC_VERSION)
    }
}

impl DynamicRegistryManager {
    #[must_use]
    pub fn new(version: JavaMinecraftVersion) -> Self {
        let mut registries = HashMap::new();
        let mut synced_order = Vec::new();

        let base_regs = puffkin_data::registry::Registry::get_synced(version);
        for reg in base_regs {
            let reg_id = if reg.registry_id.contains(':') {
                reg.registry_id.clone()
            } else {
                format!("minecraft:{}", reg.registry_id)
            };
            let dyn_reg = DynamicRegistry::new(reg_id.clone(), reg.registry_entries);
            registries.insert(reg_id.clone(), dyn_reg);
            synced_order.push(reg_id);
        }

        Self {
            base_registries: registries.clone(),
            base_synced_order: synced_order.clone(),
            registries: RwLock::new(registries),
            synced_order: RwLock::new(synced_order),
            dimension_types: RwLock::default(),
            has_runtime_entries: AtomicBool::new(false),
            sent_to_client: AtomicBool::new(false),
        }
    }

    /// Merges custom datapack entries into the dynamic registries.
    /// Existing entries update in-place preserving their network ID;
    /// new entries are appended sequentially; new registries are registered.
    ///
    /// `publish` puts the damage types in use, which the enchantments refer to.
    pub(super) fn apply_custom_registries(
        &self,
        custom_registries: HashMap<String, HashMap<String, RegistryEntryData>>,
        contents: RegistryContents,
        tag_exists: impl Fn(RegistryKey, &str) -> bool,
        publish: impl FnOnce(HashMap<String, HashMap<String, RegistryEntryData>>),
    ) -> Result<(), RegisterEntryError> {
        let mut reg_guard = self
            .registries
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if self.sent_to_client.load(Ordering::SeqCst)
            || self.has_runtime_entries.load(Ordering::Relaxed)
        {
            return Ok(());
        }

        let mut order_guard = self
            .synced_order
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);

        let mut merged_registries = self.base_registries.clone();
        let mut order = self.base_synced_order.clone();

        for (raw_reg_id, custom_entries) in &custom_registries {
            let mut custom_entries = custom_entries.clone();
            for entry in custom_entries.values_mut() {
                entry.data = entry.data.take().map(for_clients);
            }
            let reg_id = if raw_reg_id.contains(':') {
                raw_reg_id.clone()
            } else {
                format!("minecraft:{raw_reg_id}")
            };

            if let Some(existing) = merged_registries.get_mut(&reg_id) {
                let merged = super::dynamic_registry_loader::merge_dynamic_registry_entries(
                    &existing.entries,
                    &custom_entries,
                );
                *existing = DynamicRegistry::new(reg_id.clone(), merged);
            } else {
                let mut entries: Vec<_> = custom_entries.into_values().collect();
                entries.sort_by(|a, b| a.entry_id.cmp(&b.entry_id));
                let dyn_reg = DynamicRegistry::new(reg_id.clone(), entries);
                merged_registries.insert(reg_id.clone(), dyn_reg);
                order.push(reg_id);
            }
        }

        // The chunks of open worlds keep biomes by their raw id, and vanilla doesn't reload them.
        let biomes = if self.has_open_worlds() {
            reg_guard.get(biome_loader::REGISTRY).cloned()
        } else {
            self.base_registries
                .get(biome_loader::REGISTRY)
                .map(|vanilla| Worldgen::read(vanilla, contents.worldgen).map(Worldgen::install))
                .transpose()?
        };
        if let Some(biomes) = biomes {
            merged_registries.insert(biome_loader::REGISTRY.to_owned(), biomes);
        }
        self.use_dimension_types(&reg_guard, &mut merged_registries, contents.dimension_types);
        publish(custom_registries);
        if let Some(vanilla) = self.base_registries.get(enchantment_loader::REGISTRY) {
            let (registry, enchantments) =
                enchantment_loader::resolve(vanilla, contents.enchantments, tag_exists);
            Enchantment::load(enchantments);
            merged_registries.insert(registry.registry_id.clone(), registry);
        }
        *reg_guard = merged_registries;
        *order_guard = order;
        Ok(())
    }

    fn has_open_worlds(&self) -> bool {
        self.dimension_types
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .in_use
    }

    /// Gives the types of data packs their ids. Vanilla does not reload types either, so the
    /// first ones stay once a world has one.
    fn use_dimension_types(
        &self,
        current: &HashMap<String, DynamicRegistry>,
        merged: &mut HashMap<String, DynamicRegistry>,
        types: Vec<Dimension>,
    ) {
        let mut in_place = self
            .dimension_types
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if in_place.in_use {
            if let Some(registry) = current.get(dimension_type::REGISTRY) {
                merged.insert(dimension_type::REGISTRY.to_owned(), registry.clone());
            }
            return;
        }
        let Some(registry) = merged.get(dimension_type::REGISTRY) else {
            return;
        };
        let with_id = types.into_iter().filter_map(|mut dimension_type| {
            let id = registry.get_raw_id(dimension_type.type_name)?;
            dimension_type.type_id = u16::try_from(id).ok()?;
            Some((dimension_type.type_name, dimension_type))
        });
        in_place.by_name = with_id.collect();
        in_place.publish(registry);
    }

    /// The dimension `name` with a type of vanilla or a data pack. None if there is no such type.
    pub fn dimension(&self, name: &str, type_name: &str) -> Option<Dimension> {
        let mut types = self
            .dimension_types
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        types.in_use = true;
        let dimension_type = types.get(type_name)?;
        Some(custom_dimension::define(name, dimension_type))
    }

    /// `dimension` with another height, for a world that has been saved with it. Clients only
    /// know the height of a type, so they get a copy of the type with this height.
    pub fn dimension_with_height(
        &self,
        dimension: &Dimension,
        min_y: i32,
        height: i32,
    ) -> Result<Dimension, RegisterEntryError> {
        let mut registries = self
            .registries
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut order = self
            .synced_order
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut types = self
            .dimension_types
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        types.in_use = true;

        let type_name = format!("{}/{min_y}/{height}", dimension.type_name);
        if let Some(known) = types.get(&type_name) {
            return Ok(custom_dimension::define(dimension.minecraft_name, known));
        }
        // Checked under the write lock, see `get_synced_registries_for_client`.
        if self.sent_to_client.load(Ordering::SeqCst) {
            return Err(RegisterEntryError::SentToClient);
        }
        let logical_height = dimension.logical_height.min(height);
        let data = registries
            .get(dimension_type::REGISTRY)
            .and_then(|registry| registry.get_entry_data(dimension.type_name))
            .and_then(|data| dimension_type::with_height(data, min_y, height, logical_height))
            .ok_or_else(|| {
                RegisterEntryError::InvalidEntry(format!("can't read {}", dimension.type_name))
            })?;
        let id = Self::insert_entry(
            &mut registries,
            &mut order,
            dimension_type::REGISTRY,
            &type_name,
            data,
            u16::MAX.into(),
        )
        .ok_or(RegisterEntryError::RawIdLimit)?;
        let type_name: &'static str = Box::leak(type_name.into());
        let with_height = Dimension {
            type_id: id as u16,
            type_name,
            minecraft_name: type_name,
            min_y,
            height,
            logical_height,
            ..dimension.clone()
        };
        let dimension = custom_dimension::define(dimension.minecraft_name, &with_height);
        types.by_name.insert(type_name, with_height);
        if let Some(registry) = registries.get(dimension_type::REGISTRY) {
            types.publish(registry);
        }
        Ok(dimension)
    }

    /// Registers or updates a single entry in a synced dynamic registry (e.g.
    /// `"minecraft:worldgen/biome"`) and returns its assigned network raw ID.
    ///
    /// Fails without changing the registry once a client received the registries, or if a new
    /// entry would get a raw ID above `max_raw_id`.
    pub fn register_entry(
        &self,
        registry_id: &str,
        entry_id: String,
        data: Box<[u8]>,
        max_raw_id: u32,
    ) -> Result<u32, RegisterEntryError> {
        let reg_id = if registry_id.contains(':') {
            registry_id.to_string()
        } else {
            format!("minecraft:{registry_id}")
        };
        let normalized_entry = if entry_id.contains(':') {
            entry_id
        } else {
            format!("minecraft:{entry_id}")
        };

        let mut reg_guard = self
            .registries
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut order_guard = self
            .synced_order
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // Checked under the write lock, see `get_synced_registries_for_client`.
        if self.sent_to_client.load(Ordering::SeqCst) {
            return Err(RegisterEntryError::SentToClient);
        }

        let raw_id = Self::insert_entry(
            &mut reg_guard,
            &mut order_guard,
            &reg_id,
            &normalized_entry,
            data,
            max_raw_id,
        )
        .ok_or(RegisterEntryError::RawIdLimit)?;

        if reg_id == biome_loader::REGISTRY
            && let Ok(id) = u8::try_from(raw_id)
            && Biome::from_id(id).is_none()
        {
            custom_biome::add(biome_loader::without_content(id, &normalized_entry));
        }
        self.has_runtime_entries.store(true, Ordering::Relaxed);
        Ok(raw_id)
    }

    /// Adds the biome `name` to those of the data packs, or changes the one with this name.
    pub fn register_biome(
        &self,
        name: &str,
        definition: &serde_json::Value,
    ) -> Result<u8, RegisterEntryError> {
        let mut registries = self
            .registries
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut order = self
            .synced_order
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // Checked under the write lock, see `get_synced_registries_for_client`.
        if self.sent_to_client.load(Ordering::SeqCst) {
            return Err(RegisterEntryError::SentToClient);
        }

        let registry = registries
            .get(biome_loader::REGISTRY)
            .ok_or_else(|| RegisterEntryError::InvalidEntry("there are no biomes".to_owned()))?;
        let id = registry
            .get_raw_id(name)
            .unwrap_or(registry.len() as u32)
            .try_into()
            .map_err(|_| RegisterEntryError::RawIdLimit)?;
        let biome = biome_loader::read(id, name, definition, registry)
            .map_err(RegisterEntryError::InvalidEntry)?;
        Self::insert_entry(
            &mut registries,
            &mut order,
            biome_loader::REGISTRY,
            name,
            for_clients(json_to_registry_nbt_bytes(definition)),
            u8::MAX.into(),
        )
        .ok_or(RegisterEntryError::RawIdLimit)?;
        custom_biome::add(biome);
        self.has_runtime_entries.store(true, Ordering::Relaxed);
        Ok(id)
    }

    /// Adds the enchantment `name` to those of the data packs, with the next free id.
    pub fn register_enchantment(
        &self,
        name: &str,
        definition: &serde_json::Value,
    ) -> Result<(), String> {
        let mut registries = self
            .registries
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let registry = registries
            .get_mut(enchantment_loader::REGISTRY)
            .ok_or("this server has no enchantments")?;

        let entry = enchantment_loader::client_entry(name, definition);
        if registry.contains(name) {
            // A plugin that is loaded again brings the same one.
            return if registry.has_same_entry(&entry) {
                Ok(())
            } else {
                Err(format!("there already is another enchantment {name}"))
            };
        }
        // Checked under the write lock, see `get_synced_registries_for_client`.
        if self.sent_to_client.load(Ordering::SeqCst) {
            return Err(
                "a player has joined already. Register enchantments while the server starts"
                    .to_owned(),
            );
        }

        let enchantment = enchantment_loader::read(
            registry.len(),
            name,
            definition,
            registry,
            &|registry, tag| loaded_tags::ids(registry, tag).is_some(),
        )?;
        let mut entries = std::mem::take(&mut registry.entries);
        entries.push(entry);
        *registry = DynamicRegistry::new(enchantment_loader::REGISTRY.to_owned(), entries);
        self.has_runtime_entries.store(true, Ordering::Relaxed);
        Enchantment::load(Enchantment::all().copied().chain([enchantment]).collect());
        Ok(())
    }

    /// Adds the dialog `name` to those of the data packs, or changes the one with this name.
    pub fn register_dialog(&self, name: &str, dialog: NbtCompound) -> Result<(), String> {
        let data = Nbt::from(dialog).write_unnamed().to_vec();
        let entry = RegistryEntryData {
            entry_id: name.to_owned(),
            data: Some(for_clients(data.into_boxed_slice())),
        };
        let mut registries = self
            .registries
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut order = self
            .synced_order
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // Checked under the write lock, see `get_synced_registries_for_client`.
        if self.sent_to_client.load(Ordering::SeqCst) {
            // A plugin that is loaded again brings the same one.
            return match registries.get(DIALOGS) {
                Some(registry) if registry.has_same_entry(&entry) => Ok(()),
                Some(registry) if registry.contains(name) => Err(format!(
                    "a player has joined already and knows another dialog {name}. Restart the \
                     server to change it"
                )),
                _ => Err(
                    "a player has joined already. Register dialogs while the server starts"
                        .to_owned(),
                ),
            };
        }
        // Tags have 16 bits for each number.
        let max_raw_id = u16::MAX.into();
        let data = entry.data.unwrap_or_default();
        Self::insert_entry(&mut registries, &mut order, DIALOGS, name, data, max_raw_id)
            .ok_or("this server has too many dialogs")?;
        self.has_runtime_entries.store(true, Ordering::Relaxed);
        Ok(())
    }

    fn insert_entry(
        reg_guard: &mut HashMap<String, DynamicRegistry>,
        order_guard: &mut Vec<String>,
        reg_id: &str,
        normalized_entry: &str,
        data: Box<[u8]>,
        max_raw_id: u32,
    ) -> Option<u32> {
        let reg = reg_guard.entry(reg_id.to_string()).or_insert_with(|| {
            order_guard.push(reg_id.to_string());
            DynamicRegistry::new(reg_id.to_string(), Vec::new())
        });

        if let Some(existing_id) = reg.get_raw_id(normalized_entry) {
            if existing_id > max_raw_id {
                return None;
            }
            if let Some(slot) = reg.entries.get_mut(existing_id as usize) {
                slot.data = Some(data);
            }
            return Some(existing_id);
        }

        let new_idx = reg.entries.len();
        if u32::try_from(new_idx).map_or(true, |id| id > max_raw_id) {
            return None;
        }
        reg.entries.push(RegistryEntryData {
            entry_id: normalized_entry.to_string(),
            data: Some(data),
        });
        reg.id_to_index
            .insert(normalized_entry.to_string(), new_idx);
        if let Some(stripped) = normalized_entry.strip_prefix("minecraft:") {
            reg.id_to_index.insert(stripped.to_string(), new_idx);
        }
        Some(new_idx as u32)
    }

    fn find_registry<'a>(
        reg_guard: &'a HashMap<String, DynamicRegistry>,
        registry_id: &str,
    ) -> Option<&'a DynamicRegistry> {
        if let Some(reg) = reg_guard.get(registry_id) {
            return Some(reg);
        }
        registry_id.strip_prefix("minecraft:").map_or_else(
            || reg_guard.get(&format!("minecraft:{registry_id}")),
            |stripped| reg_guard.get(stripped),
        )
    }

    #[must_use]
    pub fn get_raw_id(&self, registry_id: &str, entry_id: &str) -> Option<u32> {
        let reg_guard = self
            .registries
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let reg = Self::find_registry(&reg_guard, registry_id)?;
        reg.get_raw_id(entry_id)
    }

    #[must_use]
    pub fn get_entry_id(&self, registry_id: &str, raw_id: u32) -> Option<String> {
        let reg_guard = self
            .registries
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let reg = Self::find_registry(&reg_guard, registry_id)?;
        reg.get_entry_id(raw_id).map(str::to_string)
    }

    #[must_use]
    pub fn get_entry_data(&self, registry_id: &str, entry_id: &str) -> Option<Box<[u8]>> {
        let reg_guard = self
            .registries
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let reg = Self::find_registry(&reg_guard, registry_id)?;
        reg.get_entry_data(entry_id)
            .map(|b| b.to_vec().into_boxed_slice())
    }

    #[must_use]
    pub fn contains_entry(&self, registry_id: &str, entry_id: &str) -> bool {
        let reg_guard = self
            .registries
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Self::find_registry(&reg_guard, registry_id).is_some_and(|r| r.contains(entry_id))
    }

    #[must_use]
    pub fn get_registry_entries(&self, registry_id: &str) -> Vec<RegistryEntryData> {
        let reg_guard = self
            .registries
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Self::find_registry(&reg_guard, registry_id).map_or_else(Vec::new, |r| r.entries.clone())
    }

    #[must_use]
    pub fn get_all_entry_ids(&self, registry_id: &str) -> Vec<String> {
        let reg_guard = self
            .registries
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Self::find_registry(&reg_guard, registry_id).map_or_else(Vec::new, |r| {
            r.entries.iter().map(|e| e.entry_id.clone()).collect()
        })
    }

    /// The synced registries as sent to a client. No entries can be registered after this.
    #[must_use]
    pub fn get_synced_registries_for_client(&self) -> Vec<Registry> {
        // A registration that saw the flag unset still holds the write lock, so the snapshot
        // below waits for it and includes its entry.
        self.sent_to_client.store(true, Ordering::SeqCst);
        self.get_synced_registries()
    }

    #[must_use]
    pub fn get_synced_registries(&self) -> Vec<Registry> {
        let reg_guard = self
            .registries
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let order_guard = self
            .synced_order
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);

        let mut result = Vec::with_capacity(order_guard.len());
        for id in order_guard.iter() {
            if let Some(dyn_reg) = reg_guard.get(id) {
                result.push(Registry {
                    registry_id: dyn_reg.registry_id.clone(),
                    registry_entries: dyn_reg.entries.clone(),
                });
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::datapack::dynamic_registry_loader::json_to_registry_nbt_bytes;
    use puffkin_data::custom_item;
    use puffkin_data::item::Item;

    #[test]
    fn dynamic_registry_manager_initializes_with_vanilla() {
        let manager = DynamicRegistryManager::new(CURRENT_MC_VERSION);
        let synced = manager.get_synced_registries();
        assert!(synced.len() >= 30);

        // Verify painting_variant has alban at raw_id 0
        let alban_id = manager.get_raw_id("minecraft:painting_variant", "alban");
        assert_eq!(alban_id, Some(0));
        let alban_full = manager.get_raw_id("minecraft:painting_variant", "minecraft:alban");
        assert_eq!(alban_full, Some(0));

        let name = manager.get_entry_id("minecraft:painting_variant", 0);
        assert_eq!(name, Some("minecraft:alban".to_string()));

        // Verify wolf_variant has ashen at raw_id 0 and pale at raw_id 3
        let ashen_id = manager.get_raw_id("minecraft:wolf_variant", "ashen");
        assert_eq!(ashen_id, Some(0));
        let pale_id = manager.get_raw_id("minecraft:wolf_variant", "pale");
        assert_eq!(pale_id, Some(3));
    }

    #[test]
    fn register_entry_stops_at_max_raw_id_and_updates_existing() {
        let manager = DynamicRegistryManager::new(CURRENT_MC_VERSION);
        let registry = "minecraft:worldgen/biome";
        let next_id = manager.get_registry_entries(registry).len() as u32;

        let first = manager.register_entry(registry, "test:first".into(), Box::new([1]), next_id);
        assert_eq!(first, Ok(next_id));

        let over_limit =
            manager.register_entry(registry, "test:second".into(), Box::new([2]), next_id);
        assert_eq!(over_limit, Err(RegisterEntryError::RawIdLimit));
        assert_eq!(manager.get_raw_id(registry, "test:second"), None);

        let updated = manager.register_entry(registry, "test:first".into(), Box::new([3]), next_id);
        assert_eq!(updated, Ok(next_id));
        assert_eq!(
            manager.get_registry_entries(registry)[next_id as usize]
                .data
                .as_deref(),
            Some(&[3][..])
        );

        let below_existing =
            manager.register_entry(registry, "test:first".into(), Box::new([4]), next_id - 1);
        assert_eq!(below_existing, Err(RegisterEntryError::RawIdLimit));
        assert_eq!(
            manager.get_registry_entries(registry)[next_id as usize]
                .data
                .as_deref(),
            Some(&[3][..])
        );
    }

    #[test]
    fn oversized_biome_datapack_leaves_the_current_registry_intact() {
        let manager = DynamicRegistryManager::new(CURRENT_MC_VERSION);
        let registry = "minecraft:worldgen/biome";
        let initial = manager.get_registry_entries(registry).len();
        let biomes = (initial..=256)
            .map(|i| (format!("test:biome_{i}"), biome()))
            .collect();
        let contents = RegistryContents {
            worldgen: WorldgenDefinitions::of_biomes(biomes),
            ..Default::default()
        };
        let mut published = false;
        let result = manager.apply_custom_registries(
            HashMap::new(),
            contents,
            |_, _| false,
            |_| {
                published = true;
            },
        );
        assert_eq!(result, Err(RegisterEntryError::RawIdLimit));
        assert!(!published);
        assert_eq!(manager.get_registry_entries(registry).len(), initial);
    }

    #[test]
    fn runtime_registration_freezes_datapack_raw_ids() {
        let manager = DynamicRegistryManager::new(CURRENT_MC_VERSION);
        let registry = "minecraft:worldgen/biome";
        let id = manager.register_entry(registry, "test:kept".into(), Box::new([1]), u32::MAX);

        let mut published = false;
        let biomes = HashMap::from([("test:datapack".to_owned(), biome())]);
        let contents = RegistryContents {
            worldgen: WorldgenDefinitions::of_biomes(biomes),
            ..Default::default()
        };
        assert_eq!(
            manager.apply_custom_registries(
                HashMap::new(),
                contents,
                |_, _| false,
                |_| published = true
            ),
            Ok(())
        );

        assert!(!published);
        assert!(!manager.contains_entry(registry, "test:datapack"));
        assert_eq!(manager.get_raw_id(registry, "test:kept"), id.ok());
    }

    #[test]
    fn register_entry_refuses_after_clients_got_registries() {
        let manager = DynamicRegistryManager::new(CURRENT_MC_VERSION);
        let _ = manager.get_synced_registries_for_client();

        let result = manager.register_entry(
            "minecraft:worldgen/biome",
            "test:late".into(),
            Box::new([1]),
            u32::MAX,
        );

        assert_eq!(result, Err(RegisterEntryError::SentToClient));
    }

    fn biome() -> serde_json::Value {
        serde_json::json!({
            "has_precipitation": true,
            "temperature": 0.5,
            "downfall": 0.5,
            "effects": {"water_color": "#3f76e4"},
            "carvers": [],
            "features": []
        })
    }

    /// Chunks in memory keep biomes by their raw id.
    #[test]
    fn biomes_keep_their_ids_once_a_world_is_open() {
        let manager = DynamicRegistryManager::new(CURRENT_MC_VERSION);
        let load = |names: &[&str]| {
            let biomes = names.iter().map(|name| ((*name).to_owned(), biome()));
            let contents = RegistryContents {
                worldgen: WorldgenDefinitions::of_biomes(biomes.collect()),
                ..Default::default()
            };
            manager
                .apply_custom_registries(HashMap::new(), contents, |_, _| false, |_| {})
                .unwrap();
        };
        load(&["test:b"]);
        let id = manager.get_raw_id(biome_loader::REGISTRY, "test:b");
        load(&["test:b", "test:c"]);
        assert!(manager.contains_entry(biome_loader::REGISTRY, "test:c"));
        manager
            .dimension("minecraft:overworld", "minecraft:overworld")
            .unwrap();

        load(&["test:a", "test:b"]);

        assert!(!manager.contains_entry(biome_loader::REGISTRY, "test:a"));
        assert!(manager.contains_entry(biome_loader::REGISTRY, "test:c"));
        assert_eq!(manager.get_raw_id(biome_loader::REGISTRY, "test:b"), id);
    }

    #[test]
    fn registered_biomes_are_checked() {
        let manager = DynamicRegistryManager::new(CURRENT_MC_VERSION);
        let count = manager.get_registry_entries(biome_loader::REGISTRY).len();

        let refused = manager.register_biome("test:broken", &serde_json::json!({}));
        assert!(matches!(refused, Err(RegisterEntryError::InvalidEntry(_))));
        // Loaded twice, as when its plugin is loaded again.
        for _ in 0..2 {
            let id = manager.register_biome("test:added", &biome());
            assert_eq!(id.map(usize::from), Ok(count));
        }

        let entries = manager.get_registry_entries(biome_loader::REGISTRY);
        assert_eq!(entries.len(), count + 1);
        assert_eq!(entries[count].entry_id, "test:added");
    }

    #[test]
    fn registered_enchantments_get_the_next_id() {
        let manager = DynamicRegistryManager::new(CURRENT_MC_VERSION);
        let registry = enchantment_loader::REGISTRY;
        let count = manager.get_registry_entries(registry).len();
        let mut definition = serde_json::json!({
            "description": "Life Steal",
            "supported_items": ["minecraft:diamond_sword"],
            "weight": 2,
            "max_level": 3,
            "min_cost": {"base": 1, "per_level_above_first": 10},
            "max_cost": {"base": 51, "per_level_above_first": 10},
            "anvil_cost": 4,
            "slots": ["mainhand"],
            "exclusive_set": ["minecraft:sharpness"]
        });
        let register = |name: &str, definition: &serde_json::Value| {
            manager.register_enchantment(name, definition)
        };

        assert!(register("test:broken", &serde_json::json!({})).is_err());
        assert_eq!(manager.get_registry_entries(registry).len(), count);
        // Loaded twice, as when its plugin is loaded again.
        for _ in 0..2 {
            assert_eq!(register("test:lifesteal", &definition), Ok(()));
        }
        assert_eq!(manager.get_registry_entries(registry).len(), count + 1);
        Enchantment::load(Enchantment::BUILT_IN.to_vec());
        assert_eq!(
            manager.get_raw_id(registry, "test:lifesteal"),
            u32::try_from(count).ok()
        );

        let _ = manager.get_synced_registries_for_client();
        assert_eq!(register("test:lifesteal", &definition), Ok(()));
        assert!(register("test:late", &definition).is_err());
        definition["max_level"] = 4.into();
        assert!(register("test:lifesteal", &definition).is_err());
    }

    #[test]
    fn dialogs_can_change_until_a_client_knows_them() {
        let manager = DynamicRegistryManager::new(CURRENT_MC_VERSION);
        let count = manager.get_registry_entries(DIALOGS).len();
        let register = |name: &str, title: &str| {
            let mut dialog = NbtCompound::new();
            dialog.put("title", title);
            dialog.put("type", "minecraft:notice");
            manager.register_dialog(name, dialog)
        };

        for title in ["Draft", "Lobby"] {
            assert_eq!(register("test:lobby", title), Ok(()));
        }
        assert_eq!(manager.get_registry_entries(DIALOGS).len(), count + 1);
        let id = manager.get_raw_id(DIALOGS, "test:lobby");
        assert_eq!(id, u32::try_from(count).ok());

        let _ = manager.get_synced_registries_for_client();
        assert_eq!(register("test:lobby", "Lobby"), Ok(()));
        assert!(register("test:lobby", "Draft").is_err());
        assert!(register("test:late", "Lobby").is_err());
    }

    #[test]
    fn dynamic_registry_manager_applies_custom_entries() {
        let manager = DynamicRegistryManager::new(CURRENT_MC_VERSION);
        let base_count = manager
            .get_registry_entries("minecraft:painting_variant")
            .len();

        let mut custom = HashMap::new();
        let mut custom_paintings = HashMap::new();
        custom_paintings.insert(
            "custom:mona_lisa".to_string(),
            RegistryEntryData {
                entry_id: "custom:mona_lisa".to_string(),
                data: Some(vec![1, 2, 3].into_boxed_slice()),
            },
        );
        custom.insert("minecraft:painting_variant".to_string(), custom_paintings);

        assert_eq!(
            manager.apply_custom_registries(
                custom,
                RegistryContents::default(),
                |_, _| false,
                |_| {}
            ),
            Ok(())
        );

        let new_entries = manager.get_registry_entries("minecraft:painting_variant");
        assert_eq!(new_entries.len(), base_count + 1);

        let custom_id = manager.get_raw_id("minecraft:painting_variant", "custom:mona_lisa");
        assert_eq!(custom_id, Some(base_count as u32));

        let custom_name = manager.get_entry_id("minecraft:painting_variant", base_count as u32);
        assert_eq!(custom_name, Some("custom:mona_lisa".to_string()));

        let custom_data = manager.get_entry_data("minecraft:painting_variant", "custom:mona_lisa");
        assert_eq!(custom_data, Some(vec![1, 2, 3].into_boxed_slice()));
    }

    #[test]
    fn clients_get_entries_with_items_they_know() {
        custom_item::add("registry_test:ruby", &Item::EMERALD, Vec::new(), None).unwrap();
        let dialog = serde_json::json!({"body": [{"item": {"id": "registry_test:ruby"}}]});
        let dialog = RegistryEntryData {
            entry_id: "test:shop".to_owned(),
            data: Some(json_to_registry_nbt_bytes(&dialog)),
        };
        let dialogs = HashMap::from([(dialog.entry_id.clone(), dialog)]);
        let enchantment = serde_json::json!({
            "description": "Shine",
            "supported_items": "registry_test:ruby",
            "weight": 1,
            "max_level": 1,
            "min_cost": {"base": 1, "per_level_above_first": 0},
            "max_cost": {"base": 1, "per_level_above_first": 0},
            "anvil_cost": 1,
            "slots": ["any"],
        });
        let manager = DynamicRegistryManager::new(CURRENT_MC_VERSION);
        manager
            .apply_custom_registries(
                HashMap::from([(DIALOGS.to_owned(), dialogs)]),
                RegistryContents {
                    enchantments: HashMap::from([("test:shine".to_owned(), enchantment)]),
                    ..RegistryContents::default()
                },
                |_, _| true,
                |_| {},
            )
            .unwrap();
        for (registry, entry) in [
            (DIALOGS, "test:shop"),
            (enchantment_loader::REGISTRY, "test:shine"),
        ] {
            let data = manager.get_entry_data(registry, entry).unwrap();
            let text = String::from_utf8_lossy(&data);
            assert!(text.contains("minecraft:emerald"), "{entry}");
        }
    }

    #[test]
    fn dynamic_registry_manager_creates_new_custom_registry() {
        let manager = DynamicRegistryManager::new(CURRENT_MC_VERSION);

        let mut custom = HashMap::new();
        let mut custom_magic = HashMap::new();
        custom_magic.insert(
            "custom:fire_spell".to_string(),
            RegistryEntryData {
                entry_id: "custom:fire_spell".to_string(),
                data: None,
            },
        );
        custom.insert("custom:spells".to_string(), custom_magic);

        assert_eq!(
            manager.apply_custom_registries(
                custom,
                RegistryContents::default(),
                |_, _| false,
                |_| {}
            ),
            Ok(())
        );

        let spell_id = manager.get_raw_id("custom:spells", "custom:fire_spell");
        assert_eq!(spell_id, Some(0));

        let synced = manager.get_synced_registries();
        assert!(synced.iter().any(|r| r.registry_id == "custom:spells"));
    }
}
