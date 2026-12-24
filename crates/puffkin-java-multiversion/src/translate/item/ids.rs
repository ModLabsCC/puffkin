//! Registry ids inside item components, between 26.4 and a client since 1.20.5.

use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, LazyLock, Mutex, PoisonError},
};

use pumpkin_data::{
    BlockId, attributes::Attributes, block_properties::BLOCK_ENTITY_TYPES, entity::EntityType,
    packet::CURRENT_MC_VERSION, potion::Potion, sound::Sound,
};
use pumpkin_util::version::JavaMinecraftVersion;

use crate::remap::{
    block_entity_type_id_remap::remap_block_entity_type_id_for_version,
    data_component_type_id_remap::{
        remap_data_component_type_id_for_version, remap_data_component_type_id_from_version,
    },
    entity_id_remap::remap_entity_id_for_version,
    item_id_remap::{remap_item_id_for_version, remap_item_id_from_version},
};
use crate::translate::{
    attribute, effect::effect_count, enchantment, registry::entry_names, sound, tags::block_id,
};

/// The built-in registry of goat horns before 1.21.2 made it a synced one.
const INSTRUMENTS_1_20_5: [&str; 8] = [
    "ponder_goat_horn",
    "sing_goat_horn",
    "seek_goat_horn",
    "feel_goat_horn",
    "admire_goat_horn",
    "call_goat_horn",
    "yearn_goat_horn",
    "dream_goat_horn",
];

#[derive(Clone, Copy)]
pub enum Registry {
    Attribute,
    Block,
    BlockEntity,
    Component,
    Effect,
    Enchantment,
    Entity,
    Item,
    Potion,
    Sound,
    /// A registry the server sends, by its name without namespace.
    Synced(&'static str),
}

/// A remapped id, `None` when the other version has no counterpart: the tables give `0` then.
fn known<T: Copy + PartialEq + From<u8> + Into<u32>>(id: T, mapped: T) -> Option<u32> {
    (mapped != T::from(0) || id == T::from(0)).then(|| mapped.into())
}

/// The only one of `count` 26.4 ids that is `id` for the client. New entries can share the id of
/// a similar older one.
fn inverse(id: u32, count: usize, client_id: impl Fn(u32) -> Option<u32>) -> Option<u32> {
    let mut found = (0..count as u32).filter(|&current| client_id(current) == Some(id));
    found.next().filter(|_| found.next().is_none())
}

type BlockIds = HashMap<u32, u32>;

/// 26.4 block ids by the client's, built once for each version.
fn current_blocks(client: JavaMinecraftVersion) -> Arc<BlockIds> {
    static BLOCKS: LazyLock<Mutex<BTreeMap<JavaMinecraftVersion, Arc<BlockIds>>>> =
        LazyLock::new(Mutex::default);
    BLOCKS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .entry(client)
        .or_insert_with(|| {
            let ids = (0..u32::from(BlockId::COUNT)).rev();
            Arc::new(
                ids.filter_map(|id| Some((Registry::Block.to_client(id, client)?, id)))
                    .collect(),
            )
        })
        .clone()
}

/// How many potions the client knows. New ones were only ever appended.
fn potion_count(version: JavaMinecraftVersion) -> u32 {
    if version < JavaMinecraftVersion::V_26_4 {
        u32::from(Potion::FREEZING.id)
    } else {
        u32::from(Potion::LONG_FREEZING.id) + 1
    }
}

pub fn synced_names(
    registry: &str,
    version: JavaMinecraftVersion,
) -> Option<&'static [&'static str]> {
    if registry == "instrument" && version < JavaMinecraftVersion::V_1_21_2 {
        return Some(&INSTRUMENTS_1_20_5);
    }
    entry_names(registry, version)
}

impl Registry {
    /// The client's id of a 26.4 entry, `None` when it has no such entry.
    fn to_client(self, id: u32, client: JavaMinecraftVersion) -> Option<u32> {
        let short = u16::try_from(id).ok();
        match self {
            Self::Attribute => attribute::client_id(id, client),
            Self::Block => known(id, block_id(id, client)),
            Self::BlockEntity => known(id, remap_block_entity_type_id_for_version(id, client)),
            Self::Component => known(id, remap_data_component_type_id_for_version(id, client)),
            Self::Effect => (id < effect_count(client) as u32).then_some(id),
            Self::Enchantment => enchantment::client_id(i16::try_from(id).ok()?, client)
                .and_then(|id| u32::try_from(id).ok()),
            Self::Entity => Some(remap_entity_id_for_version(short?, client).into()),
            Self::Item => known(short?, remap_item_id_for_version(short?, client)),
            Self::Potion => (id < potion_count(client)).then_some(id),
            Self::Sound => sound::client_id(short?, client).map(u32::from),
            Self::Synced(registry) => {
                let name = *synced_names(registry, CURRENT_MC_VERSION)?.get(id as usize)?;
                position(registry, name, client)
            }
        }
    }

    /// The 26.4 id of a client's entry, `None` when 26.4 has no such entry.
    fn to_current(self, id: u32, client: JavaMinecraftVersion) -> Option<u32> {
        let short = u16::try_from(id).ok();
        let inverse = |count| inverse(id, count, |id| self.to_client(id, client));
        match self {
            Self::Attribute => inverse(Attributes::ALL.len()),
            Self::Block => current_blocks(client).get(&id).copied(),
            Self::BlockEntity => inverse(BLOCK_ENTITY_TYPES.len()),
            Self::Component => known(id, remap_data_component_type_id_from_version(id, client)),
            // Only ever appended to, so what the client knows has the same id
            Self::Effect | Self::Potion => self.to_client(id, client),
            Self::Enchantment => enchantment::current_id(id as usize, client).map(|id| id as u32),
            Self::Entity => inverse(EntityType::ALL.len()),
            Self::Item => known(short?, remap_item_id_from_version(short?, client)),
            Self::Sound => inverse(Sound::NAMES.len()),
            Self::Synced(registry) => {
                let name = *synced_names(registry, client)?.get(id as usize)?;
                position(registry, name, CURRENT_MC_VERSION)
            }
        }
    }

    /// An id of `from` in `to`, one of which is 26.4.
    pub fn convert(
        self,
        id: u32,
        from: JavaMinecraftVersion,
        to: JavaMinecraftVersion,
    ) -> Option<u32> {
        if from >= CURRENT_MC_VERSION {
            self.to_client(id, to)
        } else {
            self.to_current(id, from)
        }
    }
}

/// The id of a synced entry, `name` with or without namespace.
pub fn position(registry: &str, name: &str, version: JavaMinecraftVersion) -> Option<u32> {
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    synced_names(registry, version)?
        .iter()
        .position(|entry| *entry == name)
        .map(|id| id as u32)
}
