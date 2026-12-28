//! Files of `WorldEdit` and other tools with the
//! [Sponge format](https://github.com/SpongePowered/Schematic-Specification).

use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};
use puffkin_util::math::vector3::Vector3;

use crate::{
    litematic::read_vector,
    schematic::{FileError, KEEP, Schematic, check_data_version, compounds, volume},
};

/// The first version of the format does not name one. It belongs to Minecraft 1.13.2.
const FIRST_DATA_VERSION: i32 = 1631;

pub fn read(mut root: NbtCompound) -> Result<Schematic, FileError> {
    let nbt = match root.child_tags.remove("Schematic") {
        Some(NbtTag::Compound(nbt)) => nbt,
        _ => root,
    };
    if nbt.has("Materials") {
        return Err(FileError::BeforeFlattening);
    }
    let version = nbt.get_int("Version").ok_or(FileError::UnknownFormat)?;
    if !(1..=3).contains(&version) {
        return Err(FileError::Version(version));
    }
    let data_version = nbt.get_int("DataVersion").unwrap_or(FIRST_DATA_VERSION);
    check_data_version(data_version)?;

    // They are unsigned.
    let length = |key| nbt.get_short(key).map(|length| i32::from(length as u16));
    let (Some(width), Some(height), Some(depth)) =
        (length("Width"), length("Height"), length("Length"))
    else {
        return Err(FileError::Missing("size"));
    };
    let size = Vector3::new(width, height, depth);
    let mut schematic = Schematic::new(size);

    // Version 3 has a compound for blocks and one for the data of block entities.
    let blocks = if version >= 3 {
        nbt.get_compound("Blocks")
            .ok_or(FileError::Missing("Blocks"))?
    } else {
        &nbt
    };
    let palette = blocks
        .get_compound("Palette")
        .ok_or(FileError::Missing("Palette"))?;
    let data = blocks
        .get_byte_array(if version >= 3 { "Data" } else { "BlockData" })
        .ok_or(FileError::Missing("block data"))?;
    let indices = read_indices(data, volume(size)?)?;
    let (names, numbers): (Vec<_>, Vec<_>) = palette
        .child_tags
        .iter()
        .filter_map(|(name, number)| Some((palette_entry(name), number.extract_int()?)))
        .unzip();
    let states = schematic.read_palette(names, data_version);
    let find = |index: i32| {
        numbers
            .iter()
            .position(|number| *number == index)
            .map_or(KEEP, |position| states[position])
    };
    // Usually the numbers are the positions.
    let states: Vec<_> = (0..=numbers.iter().copied().max().unwrap_or(0).min(MAX_INDEX))
        .map(find)
        .collect();
    schematic.set_blocks(Vector3::default(), size, |index| {
        states.get(indices[index] as usize).copied().unwrap_or(KEEP)
    });

    let block_entities = if version == 1 {
        "TileEntities"
    } else {
        "BlockEntities"
    };
    for nbt in compounds(blocks, block_entities) {
        if let Some([x, y, z]) = nbt.get_int_array("Pos") {
            let position = Vector3::new(*x, *y, *z);
            schematic.add_block_entity(position, read_data(nbt, version), data_version);
        }
    }
    let offset = match nbt.get_int_array("Offset") {
        Some([x, y, z]) => Vector3::new(*x, *y, *z).to_f64(),
        _ => Vector3::default(),
    };
    for nbt in compounds(&nbt, "Entities") {
        let Some(position) = nbt.get_list("Pos").and_then(read_vector) else {
            continue;
        };
        // Before version 3, WorldEdit saves where they were in the world.
        let moved = position - offset;
        let position = if version < 3 && is_inside(moved, size) || !is_inside(position, size) {
            moved
        } else {
            position
        };
        schematic.add_entity(position, read_data(nbt, version), data_version);
    }
    Ok(schematic)
}

/// The largest number a palette may use.
const MAX_INDEX: i32 = 1 << 16;

fn is_inside(position: Vector3<f64>, size: Vector3<i32>) -> bool {
    let is_between = |value: f64, size: i32| (-1.0..=f64::from(size) + 1.0).contains(&value);
    is_between(position.x, size.x)
        && is_between(position.y, size.y)
        && is_between(position.z, size.z)
}

/// Turns the variable length numbers of the blocks into normal ones.
fn read_indices(data: &[i8], volume: usize) -> Result<Vec<u32>, FileError> {
    if data.len() < volume {
        return Err(FileError::Incomplete);
    }
    let mut indices = Vec::with_capacity(volume);
    let mut number = 0;
    let mut shift = 0;
    for byte in data.iter().map(|byte| *byte as u8) {
        if shift >= u32::BITS {
            return Err(FileError::Incomplete);
        }
        number |= u32::from(byte & 0x7F) << shift;
        if byte & 0x80 == 0 {
            indices.push(number);
            (number, shift) = (0, 0);
        } else {
            shift += 7;
        }
    }
    if indices.len() < volume {
        return Err(FileError::Incomplete);
    }
    Ok(indices)
}

/// Splits `minecraft:hopper[facing=down,enabled=true]` into the parts that worlds store.
fn palette_entry(state: &str) -> NbtTag {
    let (name, properties) = state.split_once('[').unwrap_or((state, ""));
    let mut entry = NbtCompound::new();
    entry.put_string("Name", name.to_string());
    let mut values = NbtCompound::new();
    for property in properties.trim_end_matches(']').split(',') {
        if let Some((key, value)) = property.split_once('=') {
            values.put_string(key, value.to_string());
        }
    }
    if !values.is_empty() {
        entry.put_compound("Properties", values);
    }
    NbtTag::Compound(entry)
}

/// The data of an entity or block entity with its id, as worlds store it.
fn read_data(nbt: &NbtCompound, version: i32) -> NbtCompound {
    let mut data = if version >= 3 {
        nbt.get_compound("Data").cloned().unwrap_or_default()
    } else {
        nbt.clone()
    };
    data.child_tags.remove("Pos");
    data.child_tags.remove("Id");
    if let Some(id) = nbt.get_string("Id") {
        data.put_string("id", id.to_string());
    }
    data
}
