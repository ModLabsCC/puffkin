//! `LEVEL_CHUNK_WITH_LIGHT`: heightmaps, block and biome sections, block entities, light.

use super::light;
use super::util::write_compound_nbt;
use crate::block::entities::block_entity_sends_saved_update_tag;
use crate::custom_container::CustomContainerBlockEntity;
use puffkin_data::block_properties::{TrialSpawnerLikeProperties, TrialSpawnerState};
use puffkin_data::packet::clientbound::play::LEVEL_CHUNK_WITH_LIGHT;
use puffkin_nbt::compound::NbtCompound;
use puffkin_protocol::ClientPacket;
use puffkin_protocol::codec::var_int::VarInt;
use puffkin_protocol::packet::MultiVersionJavaPacket;
use puffkin_protocol::ser::{NetworkWriteExt, WritingError};
use puffkin_util::math::position::{BlockPos, get_local_cord};
use puffkin_util::version::JavaMinecraftVersion;
use puffkin_world::chunk::ChunkData;
use puffkin_world::chunk::palette::{
    BlockPalette, NetworkPalette, NetworkSerialization, SectionBiomePalette,
};
use std::io::Write;

/// Sent by the server to provide the client with the full data for a chunk.
///
/// This includes heightmaps, the actual block and biome data (organized into sections),
/// block entities (like signs or chests), and the light level information for both
/// sky and block light.
pub struct CChunkData<'a> {
    pub chunk: &'a ChunkData,
    pub biomes: &'a [SectionBiomePalette],
    pub has_skylight: bool,
}

impl MultiVersionJavaPacket for CChunkData<'_> {
    fn to_id(version: JavaMinecraftVersion) -> i32 {
        LEVEL_CHUNK_WITH_LIGHT.to_id(version)
    }
}

impl<'a> CChunkData<'a> {
    #[must_use]
    pub const fn new(
        chunk: &'a ChunkData,
        biomes: &'a [SectionBiomePalette],
        has_skylight: bool,
    ) -> Self {
        Self {
            chunk,
            biomes,
            has_skylight,
        }
    }
}

impl CChunkData<'_> {
    /// Writes vanilla's `ClientboundLevelChunkPacketData`: the packet without position and light.
    pub fn write_chunk_data(
        &self,
        write: &mut impl Write,
        version: &JavaMinecraftVersion,
    ) -> Result<(), WritingError> {
        let chunk = self.chunk;
        {
            let heightmaps = chunk
                .heightmap
                .lock()
                .map_err(|_| WritingError::Message("heightmap lock poisoned".into()))?;
            let empty = vec![0; heightmaps.longs()];
            write.write_var_int(&VarInt(3))?; // Map size
            for (index, data) in [
                (1, heightmaps.world_surface.as_deref()),
                (4, heightmaps.motion_blocking.as_deref()),
                (5, heightmaps.motion_blocking_no_leaves.as_deref()),
            ] {
                let data = data.unwrap_or(&empty);
                write.write_var_int(&VarInt(index))?;
                write.write_var_int(&VarInt(data.len() as i32))?;
                for val in data {
                    write.write_i64_be(*val)?;
                }
            }
        }

        // Snapshot NBT separately so the section and pending-entity locks never overlap.
        let mut entities_buf = Vec::new();
        let trials = self.write_block_entities(&mut entities_buf, *version)?;
        let mut sections_buf = Vec::new();
        {
            let block_sections =
                chunk.section.block_sections.read().map_err(|_| {
                    WritingError::Message("block_sections read lock poisoned".into())
                })?;
            for (section_index, block_palette) in block_sections.iter().enumerate() {
                sections_buf.write_i16_be(block_palette.non_air_block_count() as i16)?;
                sections_buf.write_i16_be(block_palette.liquid_block_count() as i16)?;
                write_palette(&mut sections_buf, block_palette.convert_network())?;

                let biomes = self.biomes.get(section_index).ok_or_else(|| {
                    WritingError::Message(format!("no upscaled biomes for section {section_index}"))
                })?;
                write_palette(&mut sections_buf, biomes.convert_network())?;
            }
            for mut trial in trials {
                if trial.is_active(&block_sections, chunk.section.min_y) {
                    trial.tag.put_long("next_mob_spawns_at", trial.next);
                }
                write_entry(
                    &mut entities_buf,
                    *version,
                    &trial.pos,
                    trial.id,
                    &trial.tag,
                )?;
            }
        }
        write.write_var_int(&sections_buf.len().try_into().map_err(|_| {
            WritingError::Message(format!(
                "{} is not representable as a VarInt!",
                sections_buf.len()
            ))
        })?)?;
        write.write_slice(&sections_buf)?;

        write.write_slice(&entities_buf)?;
        Ok(())
    }

    fn write_block_entities(
        &self,
        mut write: impl Write,
        version: JavaMinecraftVersion,
    ) -> Result<Vec<TrialSpawnerUpdate>, WritingError> {
        let chunk = self.chunk;
        let mut trials = Vec::new();
        {
            let block_entities = chunk
                .pending_block_entities
                .lock()
                .map_err(|_| WritingError::Message("block_entities lock poisoned".into()))?;
            // Clients only know the block entities of the game.
            let is_shown = |nbt: &NbtCompound| !CustomContainerBlockEntity::is_saved_in(nbt);
            let count = block_entities.values().filter(|nbt| is_shown(nbt)).count();
            write.write_var_int(&VarInt(count as i32))?;
            for (pos, nbt) in block_entities.iter().filter(|(_, nbt)| is_shown(nbt)) {
                let id = nbt.get_string("id").map_or(0, |id_str| {
                    let name = id_str.split(':').next_back().unwrap_or(id_str);
                    puffkin_data::block_properties::BLOCK_ENTITY_TYPES
                        .iter()
                        .position(|&n| n == name)
                        .unwrap_or(0)
                });
                if matches!(
                    nbt.get_string("id"),
                    Some(
                        "trial_spawner"
                            | crate::block::entities::trial_spawner::TrialSpawnerBlockEntity::ID
                    )
                ) {
                    let data = nbt.get_compound("spawner_data").unwrap_or(nbt);
                    let mut tag = NbtCompound::new();
                    if let Some(spawn) = data.get_compound("spawn_data") {
                        tag.put_compound("spawn_data", spawn.clone());
                    }
                    trials.push(TrialSpawnerUpdate {
                        pos: *pos,
                        id,
                        tag,
                        next: data.get_long("next_mob_spawns_at").unwrap_or_default(),
                    });
                    continue;
                }
                if u16::try_from(id).is_ok_and(|id| !block_entity_sends_saved_update_tag(id)) {
                    write_entry(&mut write, version, pos, id, &NbtCompound::new())?;
                    continue;
                }
                let mut client_nbt = nbt.clone();
                for key in [
                    "id",
                    "x",
                    "y",
                    "z",
                    "LootTable",
                    "LootTableSeed",
                    "SpawnPotentials",
                    // Vaults only share their `shared_data`.
                    "config",
                    "server_data",
                    "PuffkinCustomData",
                    "BukkitValues",
                ] {
                    client_nbt.child_tags.remove(key);
                }
                puffkin_data::custom_item::show_block_entity(&mut client_nbt);
                write_entry(&mut write, version, pos, id, &client_nbt)?;
            }
        }
        Ok(trials)
    }
}

impl ClientPacket for CChunkData<'_> {
    fn write_packet_data(
        &self,
        mut write: impl Write,
        version: &JavaMinecraftVersion,
    ) -> Result<(), WritingError> {
        let chunk = self.chunk;
        write.write_i32_be(chunk.x)?;
        write.write_i32_be(chunk.z)?;
        self.write_chunk_data(&mut write, version)?;

        // Same masks as LIGHT_UPDATE, see `light::sky_light_masks`.
        light::write_chunk_light(chunk, self.has_skylight, &mut write, *version)
    }
}

struct TrialSpawnerUpdate {
    pos: BlockPos,
    id: usize,
    tag: NbtCompound,
    next: i64,
}

impl TrialSpawnerUpdate {
    fn is_active(&self, sections: &[BlockPalette], min_y: i32) -> bool {
        let rel = self.pos.chunk_relative_position();
        let Some(y) = rel
            .y
            .checked_sub(min_y)
            .and_then(|y| usize::try_from(y).ok())
        else {
            return false;
        };
        let Some(section) = sections.get(y / BlockPalette::SIZE) else {
            return false;
        };
        let state = section.get(rel.x as usize, y % BlockPalette::SIZE, rel.z as usize);
        state.to_block().id == puffkin_data::BlockId::TRIAL_SPAWNER
            && TrialSpawnerLikeProperties::from_state_id(state).trial_spawner_state
                == TrialSpawnerState::Active
    }
}

fn write_entry(
    mut write: impl Write,
    version: JavaMinecraftVersion,
    pos: &BlockPos,
    id: usize,
    tag: &NbtCompound,
) -> Result<(), WritingError> {
    let local_xz = ((get_local_cord(pos.0.x) & 0xF) << 4) | (get_local_cord(pos.0.z) & 0xF);
    write.write_u8(local_xz as u8)?;
    write.write_i16_be(pos.0.y as i16)?;
    write.write_var_int(&VarInt(id as i32))?;
    write_compound_nbt(&mut write, tag, version)
}

/// One paletted container: bits per entry, palette, then the packed longs without a length.
pub fn write_palette<V: Copy + Into<VarInt>>(
    buf: &mut Vec<u8>,
    network: NetworkSerialization<V>,
) -> Result<(), WritingError> {
    buf.write_u8(network.bits_per_entry)?;
    match network.palette {
        NetworkPalette::Single(registry_id) => buf.write_var_int(&registry_id.into())?,
        NetworkPalette::Indirect(palette) => {
            buf.write_var_int(&palette.len().try_into().map_err(|_| {
                WritingError::Message(format!(
                    "{} is not representable as a VarInt!",
                    palette.len()
                ))
            })?)?;
            for registry_id in &palette {
                buf.write_var_int(&(*registry_id).into())?;
            }
        }
        NetworkPalette::Direct => {}
    }
    for packed in &network.packed_data {
        buf.write_i64_be(*packed)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use puffkin_world::biome::cached_chunk_resolver::CachedChunkBiomeResolver;

    fn test_biomes(chunk: &ChunkData) -> Box<[SectionBiomePalette]> {
        CachedChunkBiomeResolver::new(chunk, &dashmap::DashMap::default(), 0).fill_sections()
    }

    #[test]
    fn chunk_data_all_versions() {
        let chunk = ChunkData::empty(0, 0);
        let biomes = test_biomes(&chunk);
        let packet = CChunkData::new(&chunk, &biomes, true);

        let versions = [JavaMinecraftVersion::V_26_4];

        for version in versions {
            let mut buf = Vec::new();
            let id = CChunkData::to_id(version);
            assert_ne!(id, -1, "Packet ID for version {version:?} must be valid");
            assert!(
                packet.write_packet_data(&mut buf, &version).is_ok(),
                "Failed to serialize chunk data for version {version:?}"
            );
            assert!(
                !buf.is_empty(),
                "Serialized buffer must not be empty for version {version:?}"
            );
        }
    }

    #[test]
    fn trial_spawner_chunk_only_exposes_display_data_and_active_timer()
    -> Result<(), Box<dyn std::error::Error>> {
        let chunk = ChunkData::empty(0, 0);
        let pos = BlockPos::new(1, 64, 1);
        let block = &puffkin_data::Block::TRIAL_SPAWNER;
        let mut props = TrialSpawnerLikeProperties::from_state_id(block.default_state.id);
        let mut saved = NbtCompound::new();
        saved.put_string("id", "minecraft:trial_spawner".to_owned());
        saved.put_string("normal_config", "test:private".to_owned());
        saved.put_compound("spawn_data", NbtCompound::new());
        saved.put_long("next_mob_spawns_at", 42);
        chunk
            .pending_block_entities
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(pos, saved);
        let biomes = test_biomes(&chunk);
        let packet = CChunkData::new(&chunk, &biomes, true);
        for state in [
            TrialSpawnerState::WaitingForPlayers,
            TrialSpawnerState::Active,
        ] {
            props.trial_spawner_state = state;
            chunk
                .section
                .set_block_absolute_y(1, 64, 1, props.to_state_id(block));
            let mut buf = Vec::new();
            packet.write_packet_data(&mut buf, &JavaMinecraftVersion::V_26_4_1)?;
            let contains = |key: &[u8]| buf.windows(key.len()).any(|bytes| bytes == key);
            assert!(contains(b"spawn_data"));
            assert!(!contains(b"normal_config"));
            assert_eq!(
                contains(b"next_mob_spawns_at"),
                state == TrialSpawnerState::Active
            );
        }
        Ok(())
    }

    #[test]
    fn vault_chunk_only_exposes_shared_data() -> Result<(), Box<dyn std::error::Error>> {
        let chunk = ChunkData::empty(0, 0);
        let mut saved = NbtCompound::new();
        saved.put_string("id", "minecraft:vault".to_owned());
        for key in ["config", "server_data", "shared_data"] {
            saved.put_compound(key, NbtCompound::new());
        }
        chunk
            .pending_block_entities
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(BlockPos::new(1, 64, 1), saved);
        let biomes = test_biomes(&chunk);
        let mut buf = Vec::new();
        CChunkData::new(&chunk, &biomes, true)
            .write_packet_data(&mut buf, &JavaMinecraftVersion::V_26_4_1)?;
        let contains = |key: &[u8]| buf.windows(key.len()).any(|bytes| bytes == key);
        assert!(contains(b"shared_data"));
        assert!(!contains(b"config"));
        assert!(!contains(b"server_data"));
        Ok(())
    }

    #[test]
    fn populated_chunk_data_all_versions() {
        let chunk = ChunkData::empty(0, 0);
        chunk
            .section
            .set_block_absolute_y(0, 64, 0, puffkin_data::Block::STONE.default_state.id);
        chunk
            .section
            .set_block_absolute_y(1, 64, 1, puffkin_data::Block::DIRT.default_state.id);

        let mut nbt = puffkin_nbt::compound::NbtCompound::new();
        nbt.put_string("id", "minecraft:chest".to_string());
        chunk.pending_block_entities.lock().unwrap().insert(
            puffkin_util::math::position::BlockPos(puffkin_util::math::vector3::Vector3::new(
                0, 64, 0,
            )),
            nbt,
        );

        let mut command = puffkin_nbt::NbtCompound::new();
        command.put_string("id", "minecraft:command_block".to_owned());
        command.put_string("Command", "say private".to_owned());
        chunk.pending_block_entities.lock().unwrap().insert(
            puffkin_util::math::position::BlockPos::new(2, 64, 2),
            command,
        );
        let biomes = test_biomes(&chunk);
        let packet = CChunkData::new(&chunk, &biomes, true);

        let versions = [JavaMinecraftVersion::V_26_4];

        for version in versions {
            let mut buf = Vec::new();
            let id = CChunkData::to_id(version);
            assert_ne!(id, -1, "Packet ID for version {version:?} must be valid");
            assert!(
                packet.write_packet_data(&mut buf, &version).is_ok(),
                "Failed to serialize populated chunk data for version {version:?}"
            );
            assert!(
                !buf.windows(b"say private".len())
                    .any(|bytes| bytes == b"say private")
            );
            assert!(
                !buf.is_empty(),
                "Serialized buffer must not be empty for version {version:?}"
            );
        }
    }
}
