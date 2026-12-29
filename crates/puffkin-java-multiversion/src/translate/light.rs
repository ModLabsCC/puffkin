//! Light data: `LIGHT_UPDATE` and the tail of `LEVEL_CHUNK_WITH_LIGHT`.

use puffkin_data::{dimension::Dimension, packet::CURRENT_MC_VERSION};
use puffkin_protocol::{
    VarInt,
    codec::bit_set::BitSet,
    java::client::play::LightData,
    ser::{NetworkReadExt, NetworkWriteExt},
};
use puffkin_util::version::JavaMinecraftVersion;

/// Reads 26.4 light data.
pub fn decode_current_light(mut light: &[u8]) -> Option<LightData> {
    let mut data = LightData::read(&mut light, &CURRENT_MC_VERSION).ok()?;
    data.trust_edges = true;
    Some(data)
}

fn shift_mask_and_arrays(
    mask: &BitSet,
    empty_mask: &BitSet,
    arrays: &[Vec<u8>],
    lowest_section: i32,
) -> (BitSet, BitSet, Vec<Vec<u8>>) {
    let mut dst_mask = 0u64;
    let mut dst_empty = 0u64;
    let mut dst_arrays = Vec::new();
    let mut src_idx = 0usize;
    let max_bits = mask.0.len() * 64;
    for bit in 0..max_bits {
        if mask.get_bit(bit) {
            let dst_bit = bit as i32 + lowest_section;
            if let Some(arr) = arrays.get(src_idx)
                && (0..18).contains(&dst_bit)
            {
                dst_mask |= 1u64 << dst_bit;
                dst_arrays.push(arr.clone());
            }
            src_idx += 1;
        }
    }
    for dst_bit in 0..18 {
        if (dst_mask & (1u64 << dst_bit)) == 0 {
            let src_bit = usize::try_from(dst_bit - lowest_section);
            if src_bit.map_or(true, |bit| {
                bit >= empty_mask.0.len() * 64 || empty_mask.get_bit(bit)
            }) {
                dst_empty |= 1u64 << dst_bit;
            }
        }
    }
    (
        BitSet::from_u64(dst_mask),
        BitSet::from_u64(dst_empty),
        dst_arrays,
    )
}

/// Shifts a 26.4 `LightData` to the 18-bit (`Y = -1..=16`) layout expected before 1.18.
fn shift_light_for_legacy_height(light: &LightData, dimension: &Dimension) -> LightData {
    let lowest_section = dimension.min_y >> 4;
    let (sky_light_mask, empty_sky_light_mask, sky_light_arrays) = shift_mask_and_arrays(
        &light.sky_light_mask,
        &light.empty_sky_light_mask,
        &light.sky_light_arrays,
        lowest_section,
    );
    let (block_light_mask, empty_block_light_mask, block_light_arrays) = shift_mask_and_arrays(
        &light.block_light_mask,
        &light.empty_block_light_mask,
        &light.block_light_arrays,
        lowest_section,
    );
    LightData {
        trust_edges: true,
        sky_light_mask,
        block_light_mask,
        empty_sky_light_mask,
        empty_block_light_mask,
        sky_light_arrays,
        block_light_arrays,
    }
}

/// Unpacks per-section 2048-byte nibble arrays from 0 to 255: block light and sky light.
#[must_use]
pub fn inline_section_lights(
    light: &LightData,
    dimension: &Dimension,
) -> (Vec<[u8; 2048]>, Vec<[u8; 2048]>) {
    // The first bit is the section below the world.
    let first_bit = 1 - (dimension.min_y >> 4);
    let unpack = |mask: &BitSet, arrays: &[Vec<u8>], out: &mut [[u8; 2048]]| {
        let bits = (0..mask.0.len() * 64).filter(|&bit| mask.get_bit(bit));
        for (bit, array) in bits.zip(arrays) {
            if array.len() == 2048
                && let Ok(index) = usize::try_from(bit as i32 - first_bit)
                && let Some(section) = out.get_mut(index)
            {
                section.copy_from_slice(array);
            }
        }
    };
    let mut block_out = vec![[0u8; 2048]; 16];
    unpack(
        &light.block_light_mask,
        &light.block_light_arrays,
        &mut block_out,
    );

    let open_sky = if dimension.has_skylight { 0xFF } else { 0 };
    let mut sky_out = vec![[open_sky; 2048]; 16];
    let empty = &light.empty_sky_light_mask;
    for (section, bit) in sky_out.iter_mut().zip(first_bit..) {
        let bit = usize::try_from(bit).ok();
        if bit.is_some_and(|bit| bit < empty.0.len() * 64 && empty.get_bit(bit)) {
            section.fill(0);
        }
    }
    unpack(&light.sky_light_mask, &light.sky_light_arrays, &mut sky_out);

    (block_out, sky_out)
}

/// Current light data (four masks, sky and block arrays) for `version`.
pub fn write_light_data(
    light: &[u8],
    version: JavaMinecraftVersion,
    dimension: &Dimension,
    out: &mut Vec<u8>,
) -> Option<()> {
    let data = decode_current_light(light)?;
    if version < JavaMinecraftVersion::V_1_18 {
        let shifted = shift_light_for_legacy_height(&data, dimension);
        shifted.write(out, &version).ok()
    } else {
        data.write(out, &version).ok()
    }
}

/// Standalone `LIGHT_UPDATE` payload for 1.14 - 1.17.1 chunks.
pub fn write_chunk_light_packet(
    chunk_x: i32,
    chunk_z: i32,
    light: &LightData,
    version: JavaMinecraftVersion,
    dimension: &Dimension,
) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    out.write_var_int(&VarInt(chunk_x)).ok()?;
    out.write_var_int(&VarInt(chunk_z)).ok()?;
    let shifted = shift_light_for_legacy_height(light, dimension);
    shifted.write(&mut out, &version).ok()?;
    Some(out)
}

/// `LIGHT_UPDATE`: chunk x, z, light data.
pub fn light_update_from_current(
    mut payload: &[u8],
    version: JavaMinecraftVersion,
    dimension: &Dimension,
) -> Option<Vec<u8>> {
    let x = payload.get_var_int().ok()?;
    let z = payload.get_var_int().ok()?;
    let mut out = Vec::new();
    out.write_var_int(&x).ok()?;
    out.write_var_int(&z).ok()?;
    write_light_data(payload, version, dimension, &mut out)?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_become_long_arrays_before_26_3() {
        let mask = BitSet(Box::new([0b1011_0000_0001]));
        let mut light = Vec::new();
        for _ in 0..4 {
            mask.encode_with_version(&mut light, &CURRENT_MC_VERSION)
                .unwrap();
        }
        let masks_len = light.len();
        // one sky array, no block arrays
        light.write_var_int(&VarInt(1)).unwrap();
        light.write_var_int(&VarInt(2048)).unwrap();
        light.extend_from_slice(&[0x11; 2048]);
        light.write_var_int(&VarInt(0)).unwrap();

        let mut expected = Vec::new();
        for _ in 0..4 {
            crate::legacy::write_bit_set_legacy(
                &mut expected,
                &mask,
                &JavaMinecraftVersion::V_1_21_11,
            )
            .unwrap();
        }
        expected.extend_from_slice(&light[masks_len..]);

        let mut out = Vec::new();
        write_light_data(
            &light,
            JavaMinecraftVersion::V_1_21_11,
            &Dimension::OVERWORLD,
            &mut out,
        )
        .unwrap();
        assert_eq!(out, expected);
    }
}
