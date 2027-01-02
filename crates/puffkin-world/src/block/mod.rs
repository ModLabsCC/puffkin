use std::collections::HashMap;

use puffkin_data::{Block, BlockState, BlockStateId, Property, custom_block};
use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};
use puffkin_util::resource_location::ToResourceLocation;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use tracing::{error, warn};

use crate::generation::structure::template::BlockStateResolver;

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "PascalCase")]
pub struct BlockStateCodec {
    /// Block name
    #[serde(
        deserialize_with = "parse_block_name",
        serialize_with = "block_to_string"
    )]
    pub name: &'static Block,
    /// Key-value pairs of properties
    #[serde(skip_serializing_if = "Option::is_none")]
    pub properties: Option<HashMap<String, String>>,
}

fn parse_block_name<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<&'static Block, D::Error> {
    let s = String::deserialize(deserializer)?;
    let block =
        Block::from_name(s.as_str()).ok_or(serde::de::Error::custom("Invalid block name"))?;
    Ok(block)
}

fn block_to_string<S: Serializer>(block: &'static Block, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(block.name)
}

impl BlockStateCodec {
    #[must_use]
    pub fn get_state(&self) -> &'static BlockState {
        let state_id = self.get_state_id();
        BlockState::from_id(state_id)
    }

    #[must_use]
    pub const fn get_block(&self) -> &'static Block {
        self.name
    }

    /// Prefer this over `get_state` when the only the state ID is needed
    #[must_use]
    pub fn get_state_id(&self) -> BlockStateId {
        let block = self.name;

        let Some(properties_map) = &self.properties else {
            return block.default_state.id;
        };

        let properties = properties_map
            .iter()
            .filter_map(|(k, v)| Property::from_str_pair(k, v))
            .collect::<Vec<Property>>();
        block.apply_properties(block.default_state.id, &properties)
    }

    /// Vanilla `BlockState.CODEC`: the block's name for its default state, otherwise
    /// `{id, properties}`.
    #[must_use]
    pub fn state_to_nbt(state_id: BlockStateId) -> NbtTag {
        let block = Block::from_state_id(state_id);
        let name = block.to_resource_location();
        if state_id == block.default_state.id && !block.is_missing() {
            return NbtTag::String(name.into());
        }
        let mut properties = NbtCompound::new();
        for (key, value) in block.saved_properties(state_id) {
            properties.put_string(key, value.to_owned());
        }
        let mut state = NbtCompound::new();
        state.put_string("id", name);
        if !properties.is_empty() {
            state.put_compound("properties", properties);
        }
        NbtTag::Compound(state)
    }

    /// Reads a state written by [`Self::state_to_nbt`], or as `{Name, Properties}` like before
    /// 26.3. Unknown blocks give `None`.
    #[must_use]
    pub fn state_from_nbt(tag: &NbtTag) -> Option<BlockStateId> {
        BlockStateResolver::from_nbt(tag).map(|state| state.id)
    }
}

/// The state that a world saved with this name. One of a pack that is missing keeps its name and
/// its properties, and is back with the pack.
pub(crate) fn saved_state(name: &str, properties: &[(&str, &str)]) -> BlockStateId {
    if let Some(block) = Block::from_name(name) {
        return properties
            .iter()
            .filter_map(|(key, value)| block.parse_property(key, value).ok())
            .fold(block.default_state.id, |id, property| {
                block.with_property(id, property).unwrap_or(id)
            });
    }
    if !name.contains(':') || name.starts_with("minecraft:") {
        return BlockStateId::AIR;
    }
    match custom_block::missing(name, properties) {
        Ok(missing) => {
            if missing.is_new_name {
                warn!("Nothing defines block {name}. The world keeps it until its pack is back");
            }
            missing.state
        }
        Err(e) => {
            error!("Couldn't keep block {name}, which nothing defines: {e}");
            BlockStateId::AIR
        }
    }
}

#[cfg(test)]
mod test {
    use puffkin_data::BlockStateId;

    use crate::chunk::palette::BLOCK_NETWORK_MAX_BITS;

    #[test]
    fn block_state_nbt_matches_vanilla_layout() {
        use super::BlockStateCodec;
        use puffkin_data::Block;
        use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};

        let state = Block::GRASS_BLOCK.default_state.id;
        let nbt = BlockStateCodec::state_to_nbt(state);
        assert_eq!(nbt, NbtTag::String("minecraft:grass_block".into()));
        assert_eq!(BlockStateCodec::state_from_nbt(&nbt), Some(state));

        // The same state in the layouts of 26.4 and of versions before 26.3.
        let layout = |id: &str, properties: &str| {
            let mut values = NbtCompound::new();
            values.put_string("snowy", "true".to_string());
            let mut nbt = NbtCompound::new();
            nbt.put_string(id, "minecraft:grass_block".to_string());
            nbt.put_compound(properties, values);
            NbtTag::Compound(nbt)
        };
        let current = layout("id", "properties");
        let snowy = BlockStateCodec::state_from_nbt(&current).unwrap();
        assert_ne!(snowy, state);
        assert_eq!(BlockStateCodec::state_to_nbt(snowy), current);
        assert_eq!(
            BlockStateCodec::state_from_nbt(&layout("Name", "Properties")),
            Some(snowy)
        );
    }

    #[test]
    fn proper_network_bits_per_entry() {
        let addressable = 1u32 << BLOCK_NETWORK_MAX_BITS;
        assert!(
            u32::from(BlockStateId::COUNT) <= addressable,
            "We need to update our constants! {} states do not fit in {BLOCK_NETWORK_MAX_BITS} bits",
            BlockStateId::COUNT
        );
    }
}
