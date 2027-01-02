use bytes::Bytes;
use std::io::{Error, Write};
use std::ops::Range;
use xxhash_rust::xxh64::xxh64;

use puffkin_nbt::{Nbt, compound::NbtCompound};
use puffkin_world::chunk::{
    ChunkData,
    palette::{BeNetworkSerialization, BlockPalette, NetworkPalette},
};

use puffkin_protocol::{
    codec::{var_int::VarInt, var_uint::VarUInt},
    serial::PacketWrite,
};

use super::custom_blocks::KnownBlocks;

const VERSION: u8 = 9;

fn write_storage<V>(
    writer: &mut Vec<u8>,
    network_repr: BeNetworkSerialization<V>,
    network_id: impl Fn(V) -> i32,
) -> Result<(), Error> {
    (network_repr.bits_per_entry << 1 | 1).write(writer)?;

    for data in network_repr.packed_data {
        data.write(writer)?;
    }

    match network_repr.palette {
        NetworkPalette::Single(id) => VarInt(network_id(id)).write(writer)?,
        NetworkPalette::Indirect(palette) => {
            VarInt(palette.len() as i32).write(writer)?;
            for id in palette {
                VarInt(network_id(id)).write(writer)?;
            }
        }
        NetworkPalette::Direct => {}
    }
    Ok(())
}

/// Bedrock serializes the network IDs of blocks as signed varints.
fn write_block_storage(
    writer: &mut Vec<u8>,
    network_repr: BeNetworkSerialization<u32>,
) -> Result<(), Error> {
    write_storage(writer, network_repr, |id| id as i32)
}

pub struct CLevelChunk<'a> {
    // https://mojang.github.io/bedrock-protocol-docs/html/LevelChunkPacket.html
    pub dimension: i32,
    pub cache_enabled: bool,

    // https://gist.github.com/Tomcc/a96af509e275b1af483b25c543cfbf37
    // https://github.com/Mojang/bedrock-protocol-docs/blob/main/additional_docs/SubChunk%20Request%20System%20v1.18.10.md
    pub chunk: &'a ChunkData,
    pub known_blocks: KnownBlocks,
    pub block_actors: &'a [NbtCompound],
}

impl puffkin_protocol::packet::Packet for CLevelChunk<'_> {
    const PACKET_ID: i32 = 58;
}

pub type ChunkBlob = (u64, Bytes);
pub type EncodedChunk = (Vec<u8>, Vec<ChunkBlob>);

fn encode_block_actors(block_actors: &[NbtCompound]) -> Result<Vec<u8>, Error> {
    let mut encoded = Vec::new();
    for block_actor in block_actors {
        Nbt::from(block_actor.clone()).write_to_writer_bedrock(&mut encoded)?;
    }
    Ok(encoded)
}

/// The sections of a dimension. Clients can't use other heights.
const fn client_sections(dimension: i32) -> Range<i32> {
    match dimension {
        0 => -4..20,
        _ => 0..16,
    }
}

impl CLevelChunk<'_> {
    pub fn encode_chunk(
        chunk: &ChunkData,
        dimension: i32,
        cache_enabled: bool,
        known_blocks: KnownBlocks,
        block_actors: &[NbtCompound],
    ) -> Result<EncodedChunk, Error> {
        let mut writer = Vec::new();

        VarInt(chunk.x).write(&mut writer)?;
        VarInt(chunk.z).write(&mut writer)?;

        VarInt(dimension).write(&mut writer)?;
        let lowest_section = chunk.section.min_y >> 4;
        let block_sections = chunk
            .section
            .block_sections
            .read()
            .map_err(|_| Error::other("block_sections read lock poisoned"))?;
        let empty = BlockPalette::default();
        let block_sections: Vec<_> = client_sections(dimension)
            .map(|y| {
                let index = usize::try_from(y - lowest_section).ok();
                index
                    .and_then(|index| block_sections.get(index))
                    .unwrap_or(&empty)
            })
            .collect();
        // all-air sub-chunks above the highest non-air one are not sent.
        let sub_chunk_count = block_sections
            .iter()
            .rposition(|section| !section.has_only_air())
            .map_or(0, |index| index + 1);
        VarUInt(sub_chunk_count as u32).write(&mut writer)?;
        // Optional sub-chunk request limit. Puffkin sends complete chunks otherwise.
        false.write(&mut writer)?;
        cache_enabled.write(&mut writer)?;

        let mut blobs = Vec::new();

        let mut subchunk_bytes_list = Vec::with_capacity(sub_chunk_count);

        for (i, block_palette) in block_sections.iter().take(sub_chunk_count).enumerate() {
            let mut subchunk_buf = Vec::new();
            // Version 9: [version:byte][num_storages:byte][sub_chunk_index:byte]
            let y = client_sections(dimension).start + i as i32;
            let water_layer = block_palette.convert_be_water_network();
            let num_storages = if water_layer.is_some() { 2 } else { 1 };
            subchunk_buf.write_all(&[VERSION, num_storages, y as u8])?;

            let blocks = block_palette.convert_be_network(|state| known_blocks.network_id(state));
            write_block_storage(&mut subchunk_buf, blocks)?;
            if let Some(water_layer) = water_layer {
                write_block_storage(&mut subchunk_buf, water_layer)?;
            }

            subchunk_bytes_list.push(subchunk_buf);
        }

        let biome_sections = chunk
            .section
            .biome_sections
            .read()
            .map_err(|_| Error::other("biome_sections read lock poisoned"))?;

        let mut biome_buf = Vec::new();
        let highest = biome_sections.len().saturating_sub(1);
        for biome_palette in client_sections(dimension).filter_map(|y| {
            let index = usize::try_from(y - lowest_section).unwrap_or(0);
            biome_sections.get(index.min(highest))
        }) {
            write_storage(
                &mut biome_buf,
                biome_palette.convert_be_network(),
                i32::from,
            )?;
        }

        let block_actor_bytes = encode_block_actors(block_actors)?;

        if cache_enabled {
            // `Bytes::from` keeps the whole allocation, so drop the growth slack first.
            for mut subchunk_buf in subchunk_bytes_list {
                subchunk_buf.shrink_to_fit();
                let hash = xxh64(&subchunk_buf, 0);
                blobs.push((hash, Bytes::from(subchunk_buf)));
            }
            biome_buf.shrink_to_fit();
            let biome_hash = xxh64(&biome_buf, 0);
            blobs.push((biome_hash, Bytes::from(biome_buf)));

            VarUInt(blobs.len() as u32).write(&mut writer)?;
            for (hash, _) in &blobs {
                writer.write_all(&hash.to_le_bytes())?;
            }

            // Palette data is cached, but the per-chunk border and block actor data is not.
            VarUInt(u32::try_from(1 + block_actor_bytes.len()).map_err(|_| {
                Error::new(
                    std::io::ErrorKind::InvalidData,
                    "Bedrock block actor payload exceeds the packet size limit",
                )
            })?)
            .write(&mut writer)?;
            writer.write_all(&[0])?;
            writer.write_all(&block_actor_bytes)?;
        } else {
            VarUInt(0).write(&mut writer)?;

            let mut chunk_data = Vec::new();
            for subchunk_buf in subchunk_bytes_list {
                chunk_data.write_all(&subchunk_buf)?;
            }
            chunk_data.write_all(&biome_buf)?;
            chunk_data.write_all(&[0])?;
            chunk_data.write_all(&block_actor_bytes)?;

            VarUInt(chunk_data.len() as u32).write(&mut writer)?;
            writer.write_all(&chunk_data)?;
        }

        // client_biome_update: false
        false.write(&mut writer)?;

        Ok((writer, blobs))
    }
}

impl PacketWrite for CLevelChunk<'_> {
    fn write<W: Write>(&self, writer: &mut W) -> Result<(), Error> {
        let (encoded, _) = Self::encode_chunk(
            self.chunk,
            self.dimension,
            self.cache_enabled,
            self.known_blocks,
            self.block_actors,
        )?;
        writer.write_all(&encoded)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use puffkin_data::{Block, BlockState};
    use puffkin_nbt::{Nbt, compound::NbtCompound, deserializer::NbtReadHelperBedrock};
    use puffkin_world::chunk::{ChunkData, ChunkSections};

    use super::{CLevelChunk, KnownBlocks, VERSION};
    use puffkin_protocol::serial::PacketWrite;

    fn read_var_uint(data: &[u8], offset: &mut usize) -> u32 {
        let mut value = 0;
        for shift in (0..35).step_by(7) {
            let byte = data[*offset];
            *offset += 1;
            value |= u32::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return value;
            }
        }
        panic!("VarUInt is too long");
    }

    fn read_var_int(data: &[u8], offset: &mut usize) -> i32 {
        let value = read_var_uint(data, offset);
        ((value >> 1) as i32) ^ -((value & 1) as i32)
    }

    fn skip_storage(data: &[u8], offset: &mut usize) -> Vec<u32> {
        let bits_per_entry = data[*offset] >> 1;
        *offset += 1;
        if bits_per_entry != 0 {
            let entries_per_word = 32 / usize::from(bits_per_entry);
            *offset += 4096usize.div_ceil(entries_per_word) * size_of::<u32>();
        }
        let palette_len = if bits_per_entry == 0 {
            1
        } else {
            read_var_int(data, offset) as usize
        };
        (0..palette_len)
            .map(|_| read_var_int(data, offset) as u32)
            .collect()
    }

    fn empty_chunk() -> ChunkData {
        ChunkData::empty(0, 0)
    }

    #[test]
    fn biomes_follow_subchunks_without_subchunk_headers() {
        let chunk = empty_chunk();
        let mut encoded = Vec::new();
        CLevelChunk {
            dimension: 0,
            cache_enabled: false,
            chunk: &chunk,
            known_blocks: KnownBlocks::default(),
            block_actors: &[],
        }
        .write(&mut encoded)
        .unwrap();

        let mut offset = 0;
        for _ in 0..3 {
            read_var_uint(&encoded, &mut offset);
        }
        assert_eq!(read_var_uint(&encoded, &mut offset), 0); // All air -> no sub-chunks.
        assert_eq!(encoded[offset], 0); // No sub-chunk request limit.
        assert_eq!(encoded[offset + 1], 0); // Cache disabled.
        offset += 2;
        assert_eq!(read_var_uint(&encoded, &mut offset), 0);
        let raw_len = read_var_uint(&encoded, &mut offset) as usize;
        let raw = &encoded[offset..offset + raw_len];
        assert_eq!(encoded[offset + raw_len], 0); // client_biome_update: false
        assert_eq!(offset + raw_len + 1, encoded.len());

        let mut raw_offset = 0;
        for _ in 0..24 {
            assert_eq!(raw[raw_offset], 1); // No version/storage/Y prefix.
            raw_offset += 1;
            read_var_uint(raw, &mut raw_offset);
        }
        assert_eq!(raw[raw_offset], 0); // Border block count.
        assert_eq!(raw_offset + 1, raw.len());
    }

    #[test]
    fn trailing_air_sub_chunks_are_not_sent() {
        let chunk = empty_chunk();
        chunk
            .section
            .set_block_absolute_y(0, 0, 0, Block::STONE.default_state.id);

        let (encoded, _) =
            CLevelChunk::encode_chunk(&chunk, 0, false, KnownBlocks::default(), &[]).unwrap();
        let mut offset = 0;
        for _ in 0..3 {
            read_var_uint(&encoded, &mut offset);
        }
        // y = 0 is sub-chunk index 4 above min_y -64.
        assert_eq!(read_var_uint(&encoded, &mut offset), 5);
    }

    #[test]
    fn clients_get_the_part_of_a_tall_world_that_they_can_show() {
        let mut chunk = empty_chunk();
        chunk.section = ChunkSections::new(96, -512);
        for y in [-512, -64, 319, 1000] {
            chunk
                .section
                .set_block_absolute_y(0, y, 0, Block::STONE.default_state.id);
        }

        let (encoded, _) =
            CLevelChunk::encode_chunk(&chunk, 0, false, KnownBlocks::default(), &[]).unwrap();
        let mut offset = 0;
        for _ in 0..3 {
            read_var_uint(&encoded, &mut offset);
        }
        assert_eq!(read_var_uint(&encoded, &mut offset), 24);
        offset += 2; // request limit and cache flag
        read_var_uint(&encoded, &mut offset); // blob count
        read_var_uint(&encoded, &mut offset); // raw payload length
        assert_eq!(&encoded[offset..offset + 3], &[VERSION, 1, (-4i8) as u8]);
        offset += 3;
        let palette = skip_storage(&encoded, &mut offset);
        assert!(palette.contains(&BlockState::to_be_network_id(Block::STONE.default_state.id)));
    }

    #[test]
    fn block_actor_nbt_follows_the_chunk_border_data() {
        let chunk = empty_chunk();
        let mut block_actor = NbtCompound::new();
        block_actor.put_string("id", "Chest".to_string());
        block_actor.put_int("x", 1);
        block_actor.put_int("y", 64);
        block_actor.put_int("z", 2);

        let (encoded, _) =
            CLevelChunk::encode_chunk(&chunk, 0, true, KnownBlocks::default(), &[block_actor])
                .unwrap();
        let mut offset = 0;
        for _ in 0..3 {
            read_var_uint(&encoded, &mut offset);
        }
        read_var_uint(&encoded, &mut offset);
        offset += 2;
        let blob_count = read_var_uint(&encoded, &mut offset) as usize;
        offset += blob_count * size_of::<u64>();
        let raw_len = read_var_uint(&encoded, &mut offset) as usize;
        let raw = &encoded[offset..offset + raw_len];

        assert_eq!(raw[0], 0);
        let mut reader = NbtReadHelperBedrock::new(Cursor::new(&raw[1..]));
        let parsed = Nbt::read(&mut reader).unwrap();
        assert_eq!(parsed.get_string("id"), Some("Chest"));
        assert_eq!(parsed.get_int("x"), Some(1));
    }

    #[test]
    fn aquatic_blocks_use_a_secondary_water_storage() {
        let chunk = empty_chunk();
        chunk
            .section
            .set_block_absolute_y(0, -64, 0, Block::SEAGRASS.default_state.id);

        let (encoded, _) =
            CLevelChunk::encode_chunk(&chunk, 0, false, KnownBlocks::default(), &[]).unwrap();
        let mut offset = 0;
        for _ in 0..4 {
            read_var_uint(&encoded, &mut offset);
        }
        offset += 2; // request limit and cache flag
        read_var_uint(&encoded, &mut offset); // blob count
        read_var_uint(&encoded, &mut offset); // raw payload length

        assert_eq!(&encoded[offset..offset + 3], &[VERSION, 2, (-4i8) as u8]);
        offset += 3;
        skip_storage(&encoded, &mut offset);
        let water_palette = skip_storage(&encoded, &mut offset);
        assert_eq!(
            water_palette,
            [
                BlockState::to_be_network_id(Block::AIR.default_state.id),
                BlockState::to_be_network_id(Block::WATER.default_state.id),
            ]
        );
    }
}
