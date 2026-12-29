//! `LEVEL_CHUNK_WITH_LIGHT`: heightmaps, sections, block entities, light.

use std::io::Write;

use puffkin_data::block_properties::BLOCK_ENTITY_TYPES;
use puffkin_data::dimension::{Dimension, Skybox};
use puffkin_nbt::{Nbt, compound::NbtCompound, tag::NbtTag};
use puffkin_protocol::{
    VarInt,
    codec::bit_set::BitSet,
    ser::{NetworkReadExt, NetworkWriteExt},
};
use puffkin_util::{math::position::BlockPos, version::JavaMinecraftVersion};

use super::{
    biome::BiomeRemap,
    block, block_entity, ceil_log2,
    dimension_type::closest_vanilla,
    light::{
        decode_current_light, inline_section_lights, write_chunk_light_packet, write_light_data,
    },
    nbt::{split_network_nbt, write_network_nbt},
    palette::{self, PaletteFormat},
};

eras! {
    pub enum ChunkFormat {
        /// Zlib-compressed split arrays (IDs, nibbles, light, add, biomes).
        V1_7 = V_1_7_2,
        /// Uncompressed little-endian `u16` block states + light + 256-byte biomes.
        V1_8 = V_1_8,
        /// Paletted block states + 0..256 world height; light inline (< 1.14) or separate (1.14 - 1.17.1).
        V1_9 = V_1_9,
        /// Combined chunk + light, NBT heightmaps, paletted biomes.
        V1_18 = V_1_18,
        /// Heightmap map; section buffer padded as if long arrays were length-prefixed.
        V1_21_5 = V_1_21_5,
        /// Padding dropped.
        V1_21_6 = V_1_21_6,
        /// Fluid count per section. 26.4 also has a biome per block instead of per 4x4x4 cell.
        V26_1 = V_26_1,
    }
}

/// 26.4 chunk for `version` (`1.7.2` - `26.3`).
pub fn chunk_from_current(
    mut payload: &[u8],
    version: JavaMinecraftVersion,
    dimension: &Dimension,
) -> Option<Vec<u8>> {
    let format = ChunkFormat::of(version);
    if format < ChunkFormat::V1_18 {
        return legacy_chunk_from_current(payload, format, version, dimension);
    }
    let mut out = Vec::with_capacity(payload.len());
    out.write_i32_be(payload.get_i32_be().ok()?).ok()?;
    out.write_i32_be(payload.get_i32_be().ok()?).ok()?;

    heightmaps(&mut payload, format, version, &mut out)?;

    let data_len = payload.get_var_int().ok()?.0;
    let (data, rest) = payload.split_at_checked(usize::try_from(data_len).ok()?)?;
    payload = rest;
    let sections = sections(data, format, version)?;
    out.write_var_int(&VarInt(sections.len() as i32)).ok()?;
    out.extend_from_slice(&sections);

    block_entities(&mut payload, data, version, dimension, &mut out)?;
    write_light_data(payload, version, dimension, &mut out)?;
    Some(out)
}

/// Companion `LIGHT_UPDATE` payload for 1.14 - 1.17.1 chunks, where light is a separate packet.
pub fn light_from_current(
    mut payload: &[u8],
    version: JavaMinecraftVersion,
    dimension: &Dimension,
) -> Option<Vec<u8>> {
    if version < JavaMinecraftVersion::V_1_14 || version >= JavaMinecraftVersion::V_1_18 {
        return None;
    }
    let chunk_x = payload.get_i32_be().ok()?;
    let chunk_z = payload.get_i32_be().ok()?;
    let _ = read_heightmaps(&mut payload)?;
    let data_len = usize::try_from(payload.get_var_int().ok()?.0).ok()?;
    payload = payload.split_at_checked(data_len)?.1;
    read_block_entities(&mut payload)?;
    let light = decode_current_light(payload)?;
    write_chunk_light_packet(chunk_x, chunk_z, &light, version, dimension)
}

#[derive(Default)]
struct DecodedSection {
    block_count: i16,
    states: Vec<u32>,
    biomes: Vec<u32>,
}

fn read_heightmaps(read: &mut &[u8]) -> Option<Vec<(i32, Vec<i64>)>> {
    let count = read.get_var_int().ok()?.0;
    let mut maps = Vec::with_capacity(count.max(0) as usize);
    for _ in 0..count {
        let kind = read.get_var_int().ok()?.0;
        let len = read.get_var_int().ok()?.0;
        let longs = (0..len)
            .map(|_| read.get_i64_be().ok())
            .collect::<Option<Vec<_>>>()?;
        maps.push((kind, longs));
    }
    Some(maps)
}

/// The blocks in a chunk its block entities depend on, see [`block_entity::is_needed_block`].
struct NeededBlock {
    /// Position in the chunk, x in the high nibble and z in the low one.
    packed_xz: u8,
    y: i16,
    state: u32,
}

fn needed_blocks(
    mut data: &[u8],
    version: JavaMinecraftVersion,
    dimension: &Dimension,
) -> Option<Vec<NeededBlock>> {
    let mut blocks = Vec::new();
    if block_entity::needs_no_blocks(version) {
        return Some(blocks);
    }
    let mut min_y = dimension.min_y;
    while !data.is_empty() {
        let _ = data.get_i16_be().ok()?;
        let _ = data.get_i16_be().ok()?;
        palette::find(
            &mut data,
            4096,
            8,
            |state| block_entity::is_needed_block(state, version),
            |index, state| {
                blocks.push(NeededBlock {
                    packed_xz: ((index & 0xF) << 4 | (index >> 4 & 0xF)) as u8,
                    y: (min_y + (index >> 8) as i32) as i16,
                    state,
                });
            },
        )?;
        palette::find(&mut data, 4096, 8, |_| false, |_, _| ())?;
        min_y += 16;
    }
    Some(blocks)
}

struct DecodedBlockEntity<'a> {
    /// Position in the chunk, x in the high nibble and z in the low one.
    packed_xz: u8,
    y: i16,
    kind: u32,
    nbt: &'a [u8],
}

fn read_block_entities<'a>(read: &mut &'a [u8]) -> Option<Vec<DecodedBlockEntity<'a>>> {
    let count = read.get_var_int().ok()?.0;
    (0..count)
        .map(|_| {
            Some(DecodedBlockEntity {
                packed_xz: read.get_u8().ok()?,
                y: read.get_i16_be().ok()?,
                kind: read.get_var_int().ok()?.0 as u32,
                nbt: split_network_nbt(read)?,
            })
        })
        .collect()
}

fn decode_sections(mut data: &[u8], version: JavaMinecraftVersion) -> Option<Vec<DecodedSection>> {
    let biome_remap = BiomeRemap::new(version);
    let mut out = Vec::new();
    while !data.is_empty() {
        let block_count = data.get_i16_be().ok()?;
        let _fluid_count = data.get_i16_be().ok()?;
        let states = palette::unpack(&mut data, 4096, 8, |id| block::remap_state(id, version))?;
        let biomes = palette::read_biome_cells(&mut data, |id| biome_remap.get(id))?;
        out.push(DecodedSection {
            block_count,
            states,
            biomes,
        });
    }
    Some(out)
}

fn legacy_chunk_from_current(
    mut payload: &[u8],
    format: ChunkFormat,
    version: JavaMinecraftVersion,
    dimension: &Dimension,
) -> Option<Vec<u8>> {
    let chunk_x = payload.get_i32_be().ok()?;
    let chunk_z = payload.get_i32_be().ok()?;
    let maps = read_heightmaps(&mut payload)?;
    let maps = [
        (1, "WORLD_SURFACE"),
        (4, "MOTION_BLOCKING"),
        (5, "MOTION_BLOCKING_NO_LEAVES"),
    ]
    .map(|(kind, name)| {
        let map = maps.iter().find(|(other, _)| *other == kind);
        (
            name,
            legacy_heights(map.map(|(_, map)| map.as_slice()), dimension),
        )
    });

    let data_len = usize::try_from(payload.get_var_int().ok()?.0).ok()?;
    let (sec_bytes, rest) = payload.split_at_checked(data_len)?;
    payload = rest;
    let sections = legacy_sections(decode_sections(sec_bytes, version)?, dimension);

    let mut block_entities = legacy_block_entities(
        chunk_x,
        chunk_z,
        &mut payload,
        sec_bytes,
        version,
        dimension,
    )?;
    for (kind, _, data) in &mut block_entities {
        block_entity::convert(kind, data, version);
    }
    let light = decode_current_light(payload)?;

    // Their own dimension decides whether they expect sky light.
    let has_sky_light = closest_vanilla(dimension).skybox == Skybox::Overworld;
    let (block_lights, sky_lights) = inline_section_lights(&light, dimension);

    let mut chunk_mask = 0u32;
    for (i, section) in sections.iter().enumerate() {
        if section.block_count != 0 || section.states.iter().any(|&s| s != 0) {
            chunk_mask |= 1 << i;
        }
    }

    match format {
        ChunkFormat::V1_7 => encode_v1_7(
            chunk_x,
            chunk_z,
            chunk_mask as u16,
            &sections,
            &block_lights,
            &sky_lights,
            has_sky_light,
        ),
        ChunkFormat::V1_8 => encode_v1_8(
            chunk_x,
            chunk_z,
            chunk_mask as u16,
            &sections,
            &block_lights,
            &sky_lights,
            has_sky_light,
        ),
        ChunkFormat::V1_9 => encode_v1_9(
            chunk_x,
            chunk_z,
            chunk_mask,
            &maps,
            &block_entities,
            &sections,
            &block_lights,
            &sky_lights,
            has_sky_light,
            version,
        ),
        _ => None,
    }
}

fn encode_v1_7(
    chunk_x: i32,
    chunk_z: i32,
    chunk_mask: u16,
    sections: &[DecodedSection],
    block_lights: &[[u8; 2048]],
    sky_lights: &[[u8; 2048]],
    has_sky_light: bool,
) -> Option<Vec<u8>> {
    let mut extended_mask = 0u16;
    for (i, section) in sections.iter().enumerate() {
        if (chunk_mask & (1 << i)) != 0 && section.states.iter().any(|&s| (s >> 4) > 255) {
            extended_mask |= 1 << i;
        }
    }

    let mut raw = Vec::new();
    for (i, section) in sections.iter().enumerate() {
        if (chunk_mask & (1 << i)) != 0 {
            for &s in &section.states {
                raw.push(((s >> 4) & 0xFF) as u8);
            }
        }
    }
    for (i, section) in sections.iter().enumerate() {
        if (chunk_mask & (1 << i)) != 0 {
            for pair in section.states.as_chunks::<2>().0 {
                raw.push(((pair[0] & 0x0F) as u8) | (((pair[1] & 0x0F) as u8) << 4));
            }
        }
    }
    for (i, bl) in block_lights.iter().enumerate() {
        if (chunk_mask & (1 << i)) != 0 {
            raw.extend_from_slice(bl);
        }
    }
    if has_sky_light {
        for (i, sl) in sky_lights.iter().enumerate() {
            if (chunk_mask & (1 << i)) != 0 {
                raw.extend_from_slice(sl);
            }
        }
    }
    if extended_mask != 0 {
        for (i, section) in sections.iter().enumerate() {
            if (extended_mask & (1 << i)) != 0 {
                for pair in section.states.as_chunks::<2>().0 {
                    let e0 = (((pair[0] >> 4) >> 8) & 0x0F) as u8;
                    let e1 = (((pair[1] >> 4) >> 8) & 0x0F) as u8;
                    raw.push(e0 | (e1 << 4));
                }
            }
        }
    }
    write_biomes_2d_u8(&mut raw, sections.first());

    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(&raw).ok()?;
    let compressed = encoder.finish().ok()?;

    let mut out = Vec::with_capacity(18 + compressed.len());
    out.write_i32_be(chunk_x).ok()?;
    out.write_i32_be(chunk_z).ok()?;
    out.write_bool(true).ok()?;
    out.write_u16_be(chunk_mask).ok()?;
    out.write_u16_be(extended_mask).ok()?;
    out.write_i32_be(compressed.len() as i32).ok()?;
    out.extend_from_slice(&compressed);
    Some(out)
}

fn encode_v1_8(
    chunk_x: i32,
    chunk_z: i32,
    chunk_mask: u16,
    sections: &[DecodedSection],
    block_lights: &[[u8; 2048]],
    sky_lights: &[[u8; 2048]],
    has_sky_light: bool,
) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    for (i, section) in sections.iter().enumerate() {
        if (chunk_mask & (1 << i)) != 0 {
            for &s in &section.states {
                data.extend_from_slice(&(s as u16).to_le_bytes());
            }
        }
    }
    for (i, bl) in block_lights.iter().enumerate() {
        if (chunk_mask & (1 << i)) != 0 {
            data.extend_from_slice(bl);
        }
    }
    if has_sky_light {
        for (i, sl) in sky_lights.iter().enumerate() {
            if (chunk_mask & (1 << i)) != 0 {
                data.extend_from_slice(sl);
            }
        }
    }
    write_biomes_2d_u8(&mut data, sections.first());

    let mut out = Vec::with_capacity(16 + data.len());
    out.write_i32_be(chunk_x).ok()?;
    out.write_i32_be(chunk_z).ok()?;
    out.write_bool(true).ok()?;
    out.write_u16_be(chunk_mask).ok()?;
    out.write_var_int(&VarInt(data.len() as i32)).ok()?;
    out.extend_from_slice(&data);
    Some(out)
}

#[expect(clippy::too_many_arguments, clippy::too_many_lines)]
fn encode_v1_9(
    chunk_x: i32,
    chunk_z: i32,
    chunk_mask: u32,
    maps: &[(&str, [u32; 256])],
    block_entities: &[(&str, BlockPos, NbtCompound)],
    sections: &[DecodedSection],
    block_lights: &[[u8; 2048]],
    sky_lights: &[[u8; 2048]],
    has_sky_light: bool,
    version: JavaMinecraftVersion,
) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    out.write_i32_be(chunk_x).ok()?;
    out.write_i32_be(chunk_z).ok()?;

    if version < JavaMinecraftVersion::V_1_17 {
        out.write_bool(true).ok()?;
    }
    if version == JavaMinecraftVersion::V_1_16 || version == JavaMinecraftVersion::V_1_16_1 {
        out.write_bool(true).ok()?;
    }

    if version >= JavaMinecraftVersion::V_1_17 {
        crate::legacy::write_bit_set_legacy(
            &mut out,
            &BitSet(Box::new([i64::from(chunk_mask)])),
            &version,
        )
        .ok()?;
    } else {
        out.write_var_int(&VarInt(chunk_mask as i32)).ok()?;
    }

    if version >= JavaMinecraftVersion::V_1_14 {
        let mut comp = NbtCompound::new();
        for (name, heights) in maps {
            let packed = if version >= JavaMinecraftVersion::V_1_16 {
                pack_modern_data(heights, 9)
            } else {
                pack_legacy_data(heights, 9)
            };
            comp.put(name, NbtTag::LongArray(packed));
        }
        write_network_nbt(&Nbt::from(comp).write_unnamed(), version, &mut out);
    }

    if version >= JavaMinecraftVersion::V_1_15 {
        if version >= JavaMinecraftVersion::V_1_16_2 {
            out.write_var_int(&VarInt(1024)).ok()?;
        }
        for i in 0..16 {
            let sec = sections.get(i);
            for idx in 0..64 {
                let biome_id = sec.and_then(|s| s.biomes.get(idx).copied()).unwrap_or(1);
                if version >= JavaMinecraftVersion::V_1_16_2 {
                    out.write_var_int(&VarInt(biome_id as i32)).ok()?;
                } else {
                    out.write_i32_be(biome_id as i32).ok()?;
                }
            }
        }
    }

    let direct_bpe = block::direct_bits(version) as usize;
    let modern_pack = version >= JavaMinecraftVersion::V_1_16;
    let mut data_buf = Vec::new();
    for i in 0..16 {
        if (chunk_mask & (1 << i)) == 0 {
            continue;
        }
        let sec = &sections[i];
        if version >= JavaMinecraftVersion::V_1_14 {
            let non_air = sec.states.iter().filter(|&&s| s != 0).count() as i16;
            data_buf.write_i16_be(non_air).ok()?;
        }

        let mut unique = Vec::<u32>::new();
        let mut indices = Vec::<u32>::with_capacity(4096);
        let mut overflow = false;
        for &s in &sec.states {
            if let Some(pos) = unique.iter().position(|&u| u == s) {
                indices.push(pos as u32);
            } else if unique.len() < 256 {
                indices.push(unique.len() as u32);
                unique.push(s);
            } else {
                overflow = true;
                break;
            }
        }

        if overflow {
            data_buf.push(direct_bpe as u8);
            if version < JavaMinecraftVersion::V_1_13 {
                // 1.9 - 1.12.2 GlobalPalette writes a 0-length palette
                data_buf.write_var_int(&VarInt(0)).ok()?;
            }
            let packed = if modern_pack {
                pack_modern_data(&sec.states, direct_bpe)
            } else {
                pack_legacy_data(&sec.states, direct_bpe)
            };
            data_buf
                .write_list(&packed, |buf, &p| buf.write_i64_be(p))
                .ok()?;
        } else {
            let bpe = (ceil_log2(unique.len() as u32) as usize).max(4);
            data_buf.push(bpe as u8);
            data_buf.write_var_int(&VarInt(unique.len() as i32)).ok()?;
            for &state in &unique {
                data_buf.write_var_int(&VarInt(state as i32)).ok()?;
            }
            let packed = if modern_pack {
                pack_modern_data(&indices, bpe)
            } else {
                pack_legacy_data(&indices, bpe)
            };
            data_buf
                .write_list(&packed, |buf, &p| buf.write_i64_be(p))
                .ok()?;
        }

        if version < JavaMinecraftVersion::V_1_14 {
            data_buf.extend_from_slice(&block_lights[i]);
            if has_sky_light {
                data_buf.extend_from_slice(&sky_lights[i]);
            }
        }
    }

    if version < JavaMinecraftVersion::V_1_15 {
        let sec = sections.first();
        for z in 0..16 {
            for x in 0..16 {
                let idx = (z / 4) * 4 + (x / 4);
                let biome_id = sec.and_then(|s| s.biomes.get(idx).copied()).unwrap_or(1);
                if version >= JavaMinecraftVersion::V_1_13 {
                    data_buf.write_i32_be(biome_id as i32).ok()?;
                } else {
                    data_buf.push(biome_id as u8);
                }
            }
        }
    }

    out.write_var_int(&VarInt(data_buf.len() as i32)).ok()?;
    out.extend_from_slice(&data_buf);

    if version >= JavaMinecraftVersion::V_1_9_3 {
        out.write_var_int(&VarInt(block_entities.len() as i32))
            .ok()?;
        for (_, _, nbt) in block_entities {
            write_network_nbt(&Nbt::from(nbt.clone()).write_unnamed(), version, &mut out);
        }
    }

    Some(out)
}

/// Type, position and data of a chunk's block entities before 1.18.
///
/// The client creates the block entity from the block at that position. Without an entry it has
/// none, and chests, signs, beds and the like stay invisible.
fn legacy_block_entities(
    chunk_x: i32,
    chunk_z: i32,
    read: &mut &[u8],
    sections: &[u8],
    version: JavaMinecraftVersion,
    dimension: &Dimension,
) -> Option<Vec<(&'static str, BlockPos, NbtCompound)>> {
    let position = |packed_xz: u8, y: i16| {
        BlockPos::new(
            chunk_x * 16 + i32::from(packed_xz >> 4),
            i32::from(y),
            chunk_z * 16 + i32::from(packed_xz & 0xF),
        )
    };
    let blocks = needed_blocks(sections, version, dimension)?;
    let mut entities = Vec::new();
    for entity in read_block_entities(read)? {
        let kind = *BLOCK_ENTITY_TYPES.get(entity.kind as usize)?;
        let state = blocks
            .iter()
            .find(|block| (block.packed_xz, block.y) == (entity.packed_xz, entity.y))
            .map_or(0, |block| block.state);
        entities.push((entity.packed_xz, entity.y, kind, entity.nbt, state));
    }
    // They have no data of their own
    let beds = blocks
        .iter()
        .filter(|block| block_entity::is_bed(block.state))
        .map(|bed| (bed.packed_xz, bed.y, block_entity::BED, &[][..], bed.state));
    entities.extend(beds);
    entities.retain(|(_, y, ..)| (0..256).contains(y));
    Some(
        entities
            .into_iter()
            .map(|(packed_xz, y, kind, nbt, state)| {
                let position = position(packed_xz, y);
                let data = block_entity::chunk_data(kind, position, nbt, state, version);
                (kind, position, data)
            })
            .collect(),
    )
}

/// The packets for a chunk's block entities before 1.9.3, where the chunk itself has none.
pub fn block_entity_updates_from_current(
    mut payload: &[u8],
    version: JavaMinecraftVersion,
    dimension: &Dimension,
) -> Option<Vec<(i32, Vec<u8>)>> {
    let chunk_x = payload.get_i32_be().ok()?;
    let chunk_z = payload.get_i32_be().ok()?;
    read_heightmaps(&mut payload)?;
    let data_len = usize::try_from(payload.get_var_int().ok()?.0).ok()?;
    let (sections, rest) = payload.split_at_checked(data_len)?;
    payload = rest;
    let entities =
        legacy_block_entities(chunk_x, chunk_z, &mut payload, sections, version, dimension)?;
    Some(
        entities
            .into_iter()
            .filter_map(|(kind, position, data)| {
                block_entity::update(kind, position, data, version)
            })
            .collect(),
    )
}

fn write_biomes_2d_u8(out: &mut Vec<u8>, sec: Option<&DecodedSection>) {
    for z in 0..16 {
        for x in 0..16 {
            let idx = (z / 4) * 4 + (x / 4);
            let biome_id = sec.and_then(|s| s.biomes.get(idx).copied()).unwrap_or(1);
            out.push(biome_id as u8);
        }
    }
}

/// The 16 sections from 0 to 255, which are the whole world of these clients.
fn legacy_sections(
    mut sections: Vec<DecodedSection>,
    dimension: &Dimension,
) -> Vec<DecodedSection> {
    let lowest = dimension.min_y >> 4;
    let highest = sections.len().saturating_sub(1);
    (0..16)
        .map(|y| {
            let index = usize::try_from(y - lowest);
            if let Some(section) = index.ok().and_then(|index| sections.get_mut(index)) {
                let cut = std::mem::take(section);
                section.biomes.clone_from(&cut.biomes);
                return cut;
            }
            let nearest = sections.get(index.unwrap_or(0).min(highest));
            DecodedSection {
                biomes: nearest.map_or_else(Vec::new, |nearest| nearest.biomes.clone()),
                ..DecodedSection::default()
            }
        })
        .collect()
}

/// The heights of a heightmap from 0 to 256.
fn legacy_heights(map: Option<&[i64]>, dimension: &Dimension) -> [u32; 256] {
    let mut heights = [0; 256];
    let bits = u32::from(ceil_log2(dimension.height as u32 + 1));
    let columns = (u64::BITS / bits) as usize;
    for (column, height) in heights.iter_mut().enumerate() {
        let word = map.and_then(|map| map.get(column / columns)).copied();
        let raw = word.unwrap_or(0) as u64 >> ((column % columns) as u32 * bits);
        let raw = (raw & ((1 << bits) - 1)) as i32;
        if raw > 0 {
            *height = (raw + dimension.min_y).clamp(0, 256) as u32;
        }
    }
    heights
}

fn pack_modern_data(entries: &[u32], bits_per_entry: usize) -> Vec<i64> {
    if bits_per_entry == 0 {
        return Vec::new();
    }
    let per_long = 64 / bits_per_entry;
    let mut out = vec![0i64; entries.len().div_ceil(per_long)];
    for (i, &val) in entries.iter().enumerate() {
        out[i / per_long] |= (u64::from(val) << ((i % per_long) * bits_per_entry)) as i64;
    }
    out
}

fn pack_legacy_data(entries: &[u32], bpe: usize) -> Vec<i64> {
    if bpe == 0 || entries.is_empty() {
        return Vec::new();
    }
    let long_count = (entries.len() * bpe).div_ceil(64);
    let mut data = vec![0u64; long_count];
    let mask = (1u64 << bpe) - 1;
    for (index, &value) in entries.iter().enumerate() {
        let val = u64::from(value) & mask;
        let bit_index = index * bpe;
        let start = bit_index / 64;
        let end = ((index + 1) * bpe - 1) / 64;
        let shift = bit_index % 64;
        data[start] =
            (data[start] & !(mask.wrapping_shl(shift as u32))) | val.wrapping_shl(shift as u32);
        if start != end {
            let rem = 64 - shift;
            let j1 = bpe - rem;
            data[end] = ((data[end] >> j1) << j1) | (val >> rem);
        }
    }
    data.into_iter().map(|w| w as i64).collect()
}

/// 26.3 writes `(type, longs)` pairs; `ChunkFormat::V1_18` an NBT compound of long arrays.
fn heightmaps(
    read: &mut &[u8],
    format: ChunkFormat,
    version: JavaMinecraftVersion,
    out: &mut Vec<u8>,
) -> Option<()> {
    let maps = read_heightmaps(read)?;

    if format != ChunkFormat::V1_18 {
        out.write_var_int(&VarInt(maps.len() as i32)).ok()?;
        for (kind, longs) in maps {
            out.write_var_int(&VarInt(kind)).ok()?;
            out.write_var_int(&VarInt(longs.len() as i32)).ok()?;
            for long in longs {
                out.write_i64_be(long).ok()?;
            }
        }
        return Some(());
    }

    let mut compound = NbtCompound::new();
    for (kind, longs) in maps {
        let name = match kind {
            1 => "WORLD_SURFACE",
            4 => "MOTION_BLOCKING",
            5 => "MOTION_BLOCKING_NO_LEAVES",
            _ => continue,
        };
        compound.put(name, NbtTag::LongArray(longs));
    }
    write_network_nbt(&Nbt::from(compound).write_unnamed(), version, out);
    Some(())
}

/// Per section: block count, fluid count, block states, biomes. Biomes are per block since 26.4.
fn sections(
    mut data: &[u8],
    format: ChunkFormat,
    version: JavaMinecraftVersion,
) -> Option<Vec<u8>> {
    let palette_format = PaletteFormat::of(version);
    let biome_remap = BiomeRemap::new(version);
    let blocks = block::section_container(version);
    let biome_bits = biome_remap.direct_bits();

    let mut out = Vec::with_capacity(data.len());
    let mut storage_len_bytes = 0;
    while !data.is_empty() {
        out.write_i16_be(data.get_i16_be().ok()?).ok()?;
        let fluid_count = data.get_i16_be().ok()?;
        if format == ChunkFormat::V26_1 {
            out.write_i16_be(fluid_count).ok()?;
        }
        let block_longs = palette::translate(&mut data, &mut out, &blocks, palette_format)?;
        let biomes = palette::read_biome_cells(&mut data, |id| biome_remap.get(id))?;
        let biome_longs =
            palette::write_biome_cells(&mut out, &biomes, biome_bits, palette_format)?;
        storage_len_bytes +=
            VarInt(block_longs as i32).written_size() + VarInt(biome_longs as i32).written_size();
    }
    if format == ChunkFormat::V1_21_5 {
        out.resize(out.len() + storage_len_bytes, 0);
    }
    Some(out)
}

/// Packed xz, y, type, NBT. Types the client lacks are left out.
fn block_entities(
    read: &mut &[u8],
    sections: &[u8],
    version: JavaMinecraftVersion,
    dimension: &Dimension,
    out: &mut Vec<u8>,
) -> Option<()> {
    let mut block_entities = read_block_entities(read)?;
    block_entities.retain(|entity| block_entity::client_type(entity.kind, version).is_some());
    let beds = needed_blocks(sections, version, dimension)?;
    out.write_var_int(&VarInt((block_entities.len() + beds.len()) as i32))
        .ok()?;
    for entity in block_entities {
        out.write_u8(entity.packed_xz).ok()?;
        out.write_i16_be(entity.y).ok()?;
        let kind = block_entity::client_type(entity.kind, version)?;
        out.write_var_int(&VarInt(kind as i32)).ok()?;
        block_entity::write_data(entity.kind, entity.nbt, version, out);
    }
    for bed in beds {
        out.write_u8(bed.packed_xz).ok()?;
        out.write_i16_be(bed.y).ok()?;
        out.write_var_int(&VarInt(block_entity::bed_type(version)? as i32))
            .ok()?;
        let nbt = Nbt::from(NbtCompound::new()).write_unnamed();
        write_network_nbt(&nbt, version, out);
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use puffkin_data::Block;
    use puffkin_nbt::deserializer::NbtReadHelperJava;

    use super::*;

    /// The height of [`chunk`].
    const TWO_SECTIONS: Dimension = Dimension {
        min_y: 0,
        height: 32,
        ..Dimension::OVERWORLD
    };

    struct Ids<'a> {
        fluid_count: bool,
        /// Biomes per section.
        biomes: usize,
        block: &'a dyn Fn(u32) -> u32,
        biome: &'a dyn Fn(u32) -> u32,
        block_entity: &'a dyn Fn(u32) -> u32,
    }

    /// A chunk with a single-valued and an indirect section, one block entity and light.
    fn chunk(ids: &Ids) -> Vec<u8> {
        chunk_with(vec![1, 5000, 29000], ids)
    }

    /// `blocks` are the palette of the second section.
    fn chunk_with(blocks: Vec<u32>, ids: &Ids) -> Vec<u8> {
        let mut data = Vec::new();
        for (blocks, biomes) in [(vec![1], vec![0]), (blocks, vec![0, 66])] {
            data.write_i16_be(4096).unwrap();
            if ids.fluid_count {
                data.write_i16_be(0).unwrap();
            }
            for (ids_in, map, entries, bits) in [
                (blocks, ids.block, 4096usize, 4u8),
                (biomes, ids.biome, ids.biomes, 1),
            ] {
                if ids_in.len() == 1 {
                    data.write_u8(0).unwrap();
                    data.write_var_int(&VarInt(map(ids_in[0]) as i32)).unwrap();
                    continue;
                }
                data.write_u8(bits).unwrap();
                data.write_var_int(&VarInt(ids_in.len() as i32)).unwrap();
                for id in ids_in {
                    data.write_var_int(&VarInt(map(id) as i32)).unwrap();
                }
                for i in 0..entries.div_ceil(64 / bits as usize) {
                    // Blocks vary, biomes are split at y 8
                    let long = if bits == 1 {
                        let upper = if entries == 64 { 0xffff_ffff << 32 } else { -1 };
                        let is_upper = entries == 64 || i >= 32;
                        if is_upper { upper } else { 0 }
                    } else {
                        i as i64 * 0x0101
                    };
                    data.write_i64_be(long).unwrap();
                }
            }
        }

        let mut out = Vec::new();
        out.write_i32_be(3).unwrap();
        out.write_i32_be(-4).unwrap();
        out.write_var_int(&VarInt(1)).unwrap();
        out.write_var_int(&VarInt(4)).unwrap();
        out.write_var_int(&VarInt(2)).unwrap();
        out.write_i64_be(7).unwrap();
        out.write_i64_be(8).unwrap();
        out.write_var_int(&VarInt(data.len() as i32)).unwrap();
        out.extend_from_slice(&data);

        let mut nbt = NbtCompound::new();
        nbt.put("Items", NbtTag::List(Vec::new()));
        out.write_var_int(&VarInt(1)).unwrap();
        out.write_u8(0x12).unwrap();
        out.write_i16_be(64).unwrap();
        out.write_var_int(&VarInt((ids.block_entity)(5) as i32))
            .unwrap();
        out.extend_from_slice(&Nbt::from(nbt).write_unnamed());

        // Light: four empty bit sets and no arrays
        out.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
        out
    }

    #[test]
    fn sections_follow_the_clients_layout_and_ids() {
        let identity = |id| id;
        let payload = chunk(&Ids {
            fluid_count: true,
            biomes: 4096,
            block: &identity,
            biome: &identity,
            block_entity: &identity,
        });
        for (version, fluid_count) in [
            (JavaMinecraftVersion::V_1_21_11, false),
            (JavaMinecraftVersion::V_26_3, true),
        ] {
            let biomes = BiomeRemap::new(version);
            let expected = chunk(&Ids {
                fluid_count,
                biomes: 64,
                block: &|id| block::remap_state(id, version),
                biome: &|id| biomes.get(id),
                block_entity: &|id| block_entity::client_type(id, version).unwrap(),
            });
            assert_eq!(
                chunk_from_current(&payload, version, &TWO_SECTIONS).unwrap(),
                expected,
                "{version}"
            );
        }
        // 66 is the last 26.3 biome; 1.21.11 lacks it
        assert_ne!(BiomeRemap::new(JavaMinecraftVersion::V_1_21_11).get(66), 66);
    }

    /// Beds are block entities from 1.12 to 26.1.
    #[test]
    fn chunks_have_an_entry_for_each_bed() {
        let identity = |id| id;
        let bed = u32::from(Block::RED_BED.states[0].id.as_u16());
        let payload = chunk_with(
            vec![1, bed],
            &Ids {
                fluid_count: true,
                biomes: 4096,
                block: &identity,
                biome: &identity,
                block_entity: &identity,
            },
        );
        for (version, bed_type) in [
            (JavaMinecraftVersion::V_1_18, Some(23)),
            (JavaMinecraftVersion::V_1_21_11, Some(25)),
            (JavaMinecraftVersion::V_26_1, Some(25)),
            (JavaMinecraftVersion::V_26_2, None),
        ] {
            let beds = needed_blocks_of(&payload, version);
            let out = chunk_from_current(&payload, version, &TWO_SECTIONS).unwrap();
            // Position, type and an empty compound
            let empty: &[u8] = if version < JavaMinecraftVersion::V_1_20_2 {
                &[10, 0, 0, 0]
            } else {
                &[10, 0]
            };
            let entry = |bed: &NeededBlock, kind| {
                let mut entry = vec![bed.packed_xz];
                entry.write_i16_be(bed.y).unwrap();
                entry.push(kind);
                [&entry, empty].concat()
            };
            let Some(kind) = bed_type else {
                assert!(beds.is_empty());
                continue;
            };
            assert!(!beds.is_empty());
            let entries = beds.iter().flat_map(|bed| entry(bed, kind));
            let entries = entries.collect::<Vec<_>>();
            assert!(
                out.windows(entries.len()).any(|bytes| bytes == entries),
                "{version}"
            );
        }
    }

    fn needed_blocks_of(mut payload: &[u8], version: JavaMinecraftVersion) -> Vec<NeededBlock> {
        payload.get_i64_be().unwrap();
        read_heightmaps(&mut payload).unwrap();
        let len = payload.get_var_int().unwrap().0 as usize;
        needed_blocks(&payload[..len], version, &TWO_SECTIONS).unwrap()
    }

    #[test]
    fn beds_are_found_where_they_are() {
        let bed = Block::RED_BED.states[0].id.as_u16();
        let mut data = vec![0; 4];
        // 4 bits per block, a palette of air and the bed
        data.extend([4, 2, 0]);
        data.write_var_int(&VarInt(i32::from(bed))).unwrap();
        for long in 0..256 {
            // Only x 3, y 2, z 1
            let index = 2 << 8 | 1 << 4 | 3;
            let value = if long == index / 16 {
                1 << (index % 16 * 4)
            } else {
                0
            };
            data.write_i64_be(value).unwrap();
        }
        // One biome
        data.extend([0, 0]);
        let blocks = needed_blocks(&data, JavaMinecraftVersion::V_1_21_4, &TWO_SECTIONS).unwrap();
        let blocks = blocks.iter().map(|b| (b.packed_xz, b.y, b.state));
        assert_eq!(blocks.collect::<Vec<_>>(), [(0x31, 2, u32::from(bed))]);
    }

    #[test]
    fn chunks_before_1_18_are_cut_out_of_any_height() {
        let sections = |count: u32| {
            let section = |biome| DecodedSection {
                biomes: vec![biome],
                ..DecodedSection::default()
            };
            (0..count).map(section).collect::<Vec<_>>()
        };
        // The biomes are the indexes of the sections in the world.
        for (min_y, count, expected) in [
            (-512, 96, [32, 33, 47]),
            (0, 16, [0, 1, 15]),
            (16, 2, [0, 0, 1]),
            (-512, 2, [1, 1, 1]),
        ] {
            let dimension = Dimension {
                min_y,
                height: count as i32 * 16,
                ..Dimension::OVERWORLD
            };
            let cut = legacy_sections(sections(count), &dimension);
            assert_eq!(cut.len(), 16);
            assert_eq!([0, 1, 15].map(|y| cut[y].biomes[0]), expected, "{min_y}");
        }
    }

    #[test]
    fn heightmaps_of_tall_worlds_have_wider_columns() {
        let dimension = Dimension {
            min_y: -512,
            height: 1536,
            ..Dimension::OVERWORLD
        };
        // 11 bits per column: 100, 0 and 500 above the bottom, then 1500
        let first = [612, 512, 1012, 1500]
            .iter()
            .rfold(0, |bits, height| bits << 11 | height);
        let heights = legacy_heights(Some(&[first, 700]), &dimension);
        assert_eq!(heights[..6], [100, 0, 256, 256, 0, 188]);
    }

    #[test]
    fn older_chunks_end_with_their_block_entities() {
        let identity = |id| id;
        let payload = chunk(&Ids {
            fluid_count: true,
            biomes: 4096,
            block: &identity,
            biome: &identity,
            block_entity: &identity,
        });
        let mut expected = NbtCompound::new();
        expected.put_string("id", format!("minecraft:{}", BLOCK_ENTITY_TYPES[5]));
        // Chunk 3 -4, packed position 0x12
        expected.put_int("x", 49);
        expected.put_int("y", 64);
        expected.put_int("z", -62);
        expected.put_list("Items", Vec::new());
        let len = Nbt::from(expected.clone()).write_unnamed().len();
        for version in [
            JavaMinecraftVersion::V_1_9_3,
            JavaMinecraftVersion::V_1_12_2,
            JavaMinecraftVersion::V_1_16_4,
            JavaMinecraftVersion::V_1_17_1,
        ] {
            let out = chunk_from_current(&payload, version, &TWO_SECTIONS).unwrap();
            // One entry, its root compound with an empty name; the fields have no fixed order
            let tail = &out[out.len() - len - 3..];
            assert_eq!(tail[0], 1, "{version}");
            let mut cursor = std::io::Cursor::new(&tail[1..]);
            let nbt = Nbt::read(&mut NbtReadHelperJava::new(&mut cursor)).unwrap();
            assert_eq!(nbt, Nbt::from(expected.clone()), "{version}");
        }
        // Not part of the packet yet
        let out = chunk_from_current(&payload, JavaMinecraftVersion::V_1_9, &TWO_SECTIONS).unwrap();
        assert!(!out.windows(4).any(|bytes| bytes == b"mine"));
    }
}
