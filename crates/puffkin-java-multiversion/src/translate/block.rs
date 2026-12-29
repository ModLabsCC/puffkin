//! Block states: `BLOCK_UPDATE`, `SECTION_BLOCKS_UPDATE`, chunk palettes.

use std::sync::{Mutex, PoisonError};

use puffkin_protocol::{
    VarInt,
    codec::var_long::VarLong,
    ser::{NetworkReadExt, NetworkWriteExt},
};
use puffkin_util::{math::position::BlockPos, version::JavaMinecraftVersion};

use super::{ceil_log2, palette::Container};
use crate::legacy::block_pos_to_version;
use crate::remap::block_state_remap::remap_block_state_for_version;

#[must_use]
pub fn remap_state(id: u32, version: JavaMinecraftVersion) -> u32 {
    u16::try_from(id).map_or(0, |id| {
        u32::from(remap_block_state_for_version(id, version))
    })
}

/// Width of the client's global block state palette, from the highest state 26.4 maps to.
pub fn direct_bits(version: JavaMinecraftVersion) -> u8 {
    static CACHE: Mutex<Vec<(JavaMinecraftVersion, u8)>> = Mutex::new(Vec::new());
    let mut cache = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(&(_, bits)) = cache.iter().find(|(v, _)| *v == version) {
        return bits;
    }
    let max = (0..=u16::MAX)
        .map(|id| remap_block_state_for_version(id, version))
        .max()
        .unwrap_or(0);
    let bits = ceil_log2(u32::from(max) + 1);
    cache.push((version, bits));
    bits
}

/// The blocks of a chunk section.
pub fn section_container(version: JavaMinecraftVersion) -> Container<impl Fn(u32) -> u32> {
    Container {
        entries: 4096,
        max_indirect_bits: 8,
        direct_bits: direct_bits(version),
        remap: move |id| remap_state(id, version),
    }
}

/// `BLOCK_UPDATE`: position, state.
pub fn block_update_from_current(
    mut payload: &[u8],
    version: JavaMinecraftVersion,
) -> Option<Vec<u8>> {
    let raw_pos = payload.get_i64_be().ok()?;
    let pos_bytes = raw_pos.to_be_bytes();
    let mut pos_slice = pos_bytes.as_slice();
    let pos = pos_slice
        .get_block_pos(&puffkin_data::packet::CURRENT_MC_VERSION)
        .ok()?;
    if version < JavaMinecraftVersion::V_1_18 && !(0..256).contains(&pos.0.y) {
        return None;
    }
    let state = payload.get_var_int().ok()?.0 as u32;
    let remapped = remap_state(state, version);
    let mut out = Vec::new();
    if version <= JavaMinecraftVersion::V_1_7_6 {
        out.write_i32_be(pos.0.x).ok()?;
        out.write_u8(pos.0.y as u8).ok()?;
        out.write_i32_be(pos.0.z).ok()?;
        out.write_var_int(&VarInt((remapped >> 4) as i32)).ok()?;
        out.write_u8((remapped & 0xF) as u8).ok()?;
    } else {
        out.write_i64_be(block_pos_to_version(raw_pos, &version))
            .ok()?;
        out.write_var_int(&VarInt(remapped as i32)).ok()?;
    }
    Some(out)
}

eras! {
    pub enum SectionUpdateFormat {
        /// Per chunk: positions and block ids with metadata as `i16`s, after their byte length.
        V1_7 = V_1_7_2,
        /// Positions as `i16`s and `VarInt` states.
        V1_8 = V_1_8,
        /// Per section with packed var long entries and a light flag.
        V1_16_2 = V_1_16_2,
        /// Light flag removed; same as 26.4.
        V1_20 = V_1_20,
    }
}

/// `SECTION_BLOCKS_UPDATE`: `state << 12 | local position` entries.
// TODO: SectionUpdateFormat::V1_7.
pub fn section_blocks_update_from_current(
    mut payload: &[u8],
    version: JavaMinecraftVersion,
) -> Option<Vec<u8>> {
    let format = SectionUpdateFormat::of(version);
    let section = payload.get_i64_be().ok()?;
    let section_y = (section << 44) >> 44;
    if version < JavaMinecraftVersion::V_1_18 && !(0..16).contains(&section_y) {
        return None;
    }
    let count = payload.get_var_int().ok()?;
    let mut out = Vec::new();
    if format < SectionUpdateFormat::V1_16_2 {
        out.write_i32_be((section >> 42) as i32).ok()?;
        out.write_i32_be(((section << 22) >> 42) as i32).ok()?;
        if format == SectionUpdateFormat::V1_7 {
            out.write_i16_be(count.0 as i16).ok()?;
            out.write_i32_be(count.0 * 4).ok()?;
        } else {
            out.write_var_int(&count).ok()?;
        }
        for _ in 0..count.0 {
            let entry = payload.get_var_long().ok()?.0;
            let (x, z, y) = ((entry >> 8) & 0xF, (entry >> 4) & 0xF, entry & 0xF);
            let position = x << 12 | z << 8 | section_y << 4 | y;
            out.write_i16_be(position as i16).ok()?;
            let state = remap_state((entry >> 12) as u32, version);
            if format == SectionUpdateFormat::V1_7 {
                out.write_i16_be(state as i16).ok()?;
            } else {
                out.write_var_int(&VarInt(state as i32)).ok()?;
            }
        }
        return Some(out);
    }
    out.write_i64_be(section).ok()?;
    if format == SectionUpdateFormat::V1_16_2 {
        out.write_bool(false).ok()?;
    }
    out.write_var_int(&count).ok()?;
    for _ in 0..count.0 {
        let entry = payload.get_var_long().ok()?.0 as u64;
        let state = remap_state((entry >> 12) as u32, version);
        let packed = (u64::from(state) << 12) | (entry & 0xFFF);
        out.write_var_long(&VarLong(packed as i64)).ok()?;
    }
    Some(out)
}

/// The position and current state in a `BLOCK_UPDATE`.
#[must_use]
pub fn updated_block(mut payload: &[u8]) -> Option<(BlockPos, u32)> {
    let position = BlockPos::from_i64(payload.get_i64_be().ok()?);
    Some((position, payload.get_var_int().ok()?.0 as u32))
}

/// The positions and current states in a `SECTION_BLOCKS_UPDATE`.
#[must_use]
pub fn section_updates(mut payload: &[u8]) -> Option<Vec<(BlockPos, u32)>> {
    let section = payload.get_i64_be().ok()?;
    let (x, y, z) = (section >> 42, section << 44 >> 44, section << 22 >> 42);
    let count = payload.get_var_int().ok()?.0;
    (0..count)
        .map(|_| {
            let entry = payload.get_var_long().ok()?.0;
            let position = BlockPos::new(
                (x * 16 + (entry >> 8 & 0xF)) as i32,
                (y * 16 + (entry & 0xF)) as i32,
                (z * 16 + (entry >> 4 & 0xF)) as i32,
            );
            Some((position, (entry >> 12) as u32))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use puffkin_data::{Block, BlockStateId, item::Item};

    use crate::remap::item_id_remap::{remap_item_id_for_version, remap_item_id_from_version};

    use super::*;

    /// Whether a version before 1.13 has the block.
    fn has_block(id: u32, version: JavaMinecraftVersion) -> bool {
        use JavaMinecraftVersion as V;
        match version {
            _ if version < V::V_1_8 => matches!(id, 0..=164 | 170..=175),
            _ if version < V::V_1_9 => id <= 197,
            _ if version < V::V_1_10 => matches!(id, 0..=212 | 255),
            _ if version < V::V_1_11 => matches!(id, 0..=217 | 255),
            _ if version < V::V_1_12 => matches!(id, 0..=234 | 255),
            _ => matches!(id, 0..=252 | 255),
        }
    }

    fn has_item(id: u32, version: JavaMinecraftVersion) -> bool {
        use JavaMinecraftVersion as V;
        if id < 256 {
            return has_block(id, version);
        }
        // Records
        if id >= 2256 {
            return id <= 2267;
        }
        match version {
            _ if version < V::V_1_8 => matches!(id, 256..=408 | 417..=422),
            _ if version < V::V_1_9 => matches!(id, 256..=425 | 427..=431),
            _ if version < V::V_1_11 => id <= 448,
            _ if version < V::V_1_12 => id <= 452,
            _ => id <= 453,
        }
    }

    fn before_1_13() -> impl Iterator<Item = JavaMinecraftVersion> {
        crate::legacy::KNOWN_VERSIONS
            .iter()
            .copied()
            .filter(|version| *version < JavaMinecraftVersion::V_1_13)
    }

    /// Two blocks of the section at 2, 6, -3: stone at 1, 3, 5 and dirt at 15, 0, 2.
    #[test]
    fn section_updates_are_per_chunk_before_1_16_2() {
        let entry = |block: &Block, x: i64, y: i64, z: i64| {
            VarLong(i64::from(block.default_state.id.as_u16()) << 12 | x << 8 | z << 4 | y)
        };
        let mut current = Vec::new();
        current
            .write_i64_be(2 << 42 | (-3 & 0x3F_FFFF) << 20 | 6)
            .unwrap();
        current.write_var_int(&VarInt(2)).unwrap();
        current
            .write_var_long(&entry(&Block::STONE, 1, 3, 5))
            .unwrap();
        current
            .write_var_long(&entry(&Block::DIRT, 15, 0, 2))
            .unwrap();
        let translate = |version| section_blocks_update_from_current(&current, version).unwrap();

        let chunk = [0, 0, 0, 2, 0xFF, 0xFF, 0xFF, 0xFD];
        let mut expected = chunk.to_vec();
        expected.extend([0, 2, 0, 0, 0, 8]);
        expected.extend([0x15, 99, 0, 1 << 4, 0xF2, 96, 0, 3 << 4]);
        assert_eq!(translate(JavaMinecraftVersion::V_1_7_6), expected);

        let mut expected = chunk.to_vec();
        expected.extend([2, 0x15, 99, 1 << 4, 0xF2, 96, 3 << 4]);
        assert_eq!(translate(JavaMinecraftVersion::V_1_12_2), expected);

        // Flattened ids since 1.13
        let mut expected = chunk.to_vec();
        expected.extend([2, 0x15, 99, 1, 0xF2, 96, 10]);
        assert_eq!(translate(JavaMinecraftVersion::V_1_16_1), expected);
        assert_eq!(translate(JavaMinecraftVersion::V_1_16_2)[8], 0);
    }

    /// Clients show blocks they lack as air, and players fall through them.
    #[test]
    fn older_clients_have_every_block_and_item() {
        for version in before_1_13() {
            for state in (0..u16::MAX).map_while(BlockStateId::new) {
                let client = remap_state(u32::from(state.as_u16()), version);
                assert!(
                    has_block(client >> 4, version),
                    "{version} {}: {}",
                    Block::from_state_id(state).name,
                    client >> 4
                );
            }
            for item in (0..Item::BUILT_IN_COUNT).filter_map(Item::from_id) {
                let client = u32::from(remap_item_id_for_version(item.id, version));
                assert!(
                    has_item(client >> 4, version),
                    "{version} {}: {}",
                    item.registry_key,
                    client >> 4
                );
            }
        }
    }

    #[test]
    fn new_blocks_have_a_replacement() {
        use JavaMinecraftVersion as V;
        for (block, version, id, metadata) in [
            (&Block::DIRT_PATH, V::V_1_9, 208, 0),
            (&Block::DIRT_PATH, V::V_1_8, 3, 1),
            (&Block::DIRT_PATH, V::V_1_7_6, 3, 1),
            (&Block::RED_CONCRETE, V::V_1_12_2, 251, 14),
            (&Block::RED_CONCRETE, V::V_1_11, 159, 14),
            (&Block::MAGMA_BLOCK, V::V_1_9_3, 87, 0),
            (&Block::SLIME_BLOCK, V::V_1_8, 165, 0),
            (&Block::SLIME_BLOCK, V::V_1_7_6, 95, 5),
        ] {
            let state = u32::from(block.default_state.id.as_u16());
            assert_eq!(
                remap_state(state, version),
                id << 4 | metadata,
                "{} {version}",
                block.name
            );
        }
    }

    /// A replacement must not change the item it stands in for.
    #[test]
    fn replacements_stay_themselves_on_the_way_back() {
        for version in before_1_13() {
            for item in [
                &Item::RED_TERRACOTTA,
                &Item::WHITE_WOOL,
                &Item::OAK_FENCE,
                &Item::QUARTZ,
                &Item::NETHERRACK,
                &Item::COARSE_DIRT,
                &Item::ARROW,
                &Item::POTION,
            ] {
                let client = remap_item_id_for_version(item.id, version);
                assert_eq!(
                    remap_item_id_from_version(client, version),
                    item.id,
                    "{version} {}",
                    item.registry_key
                );
            }
        }
    }
}
