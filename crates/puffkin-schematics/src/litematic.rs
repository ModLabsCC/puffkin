//! Files of the Litematica mod.

use puffkin_data::{Block, fluid::Fluid};
use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};
use puffkin_util::{
    encompassing_bits,
    math::{position::BlockPos, vector3::Vector3},
};
use puffkin_world::tick::TickPriority;

use crate::schematic::{
    FileError, KEEP, Schematic, TickTarget, WaitingTick, check_data_version, compounds, volume,
};

/// The least bits per block.
const MIN_BITS: u8 = 2;
/// The farthest a region can be from the others.
const MAX_DISTANCE: i32 = 30_000_000;

/// One of the boxes a file consists of.
struct Region {
    nbt: NbtCompound,
    /// The corner the player selected first. Entities are relative to it, the rest to `corner`.
    position: Vector3<i32>,
    corner: Vector3<i32>,
    size: Vector3<i32>,
}

impl Region {
    fn read(nbt: NbtCompound) -> Result<Self, FileError> {
        let position = read_position(nbt.get_compound("Position"), "Position")?;
        let size = read_position(nbt.get_compound("Size"), "Size")?;
        // A negative size goes to the other side of the first corner.
        let corner = |position: i32, size: i32| position + (size + 1).min(0);
        Ok(Self {
            position,
            corner: Vector3::new(
                corner(position.x, size.x),
                corner(position.y, size.y),
                corner(position.z, size.z),
            ),
            size: Vector3::new(size.x.abs(), size.y.abs(), size.z.abs()),
            nbt,
        })
    }

    fn add_to(
        mut self,
        schematic: &mut Schematic,
        origin: Vector3<i32>,
        data_version: i32,
    ) -> Result<(), FileError> {
        let volume = volume(self.size)?;
        let corner = self.corner - origin;
        let Some(NbtTag::List(palette)) = self.nbt.child_tags.remove("BlockStatePalette") else {
            return Err(FileError::Missing("BlockStatePalette"));
        };
        if palette.is_empty() {
            return Err(FileError::Missing("BlockStatePalette"));
        }
        let palette = schematic.read_palette(palette, data_version);
        let data = self.nbt.get_long_array("BlockStates").unwrap_or_default();
        let bits = usize::from(encompassing_bits(palette.len()).max(MIN_BITS));
        if data.len() < (volume * bits).div_ceil(64) {
            return Err(FileError::Incomplete);
        }
        schematic.set_blocks(corner, self.size, |index| {
            palette
                .get(entry(data, bits, index))
                .copied()
                .unwrap_or(KEEP)
        });

        for nbt in compounds(&self.nbt, "TileEntities") {
            // Some tools leave broken ones without a position behind.
            if let Ok(position) = read_position(Some(nbt), "position") {
                schematic.add_block_entity(corner + position, nbt.clone(), data_version);
            }
        }
        let first = (self.position - origin).to_f64();
        for nbt in compounds(&self.nbt, "Entities") {
            if let Some(position) = nbt.get_list("Pos").and_then(read_vector) {
                schematic.add_entity(first + position, nbt.clone(), data_version);
            }
        }
        for nbt in compounds(&self.nbt, "PendingBlockTicks") {
            let block = nbt.get_string("Block").and_then(Block::from_name);
            schematic
                .ticks
                .extend(read_tick(nbt, corner, block.map(TickTarget::Block)));
        }
        for nbt in compounds(&self.nbt, "PendingFluidTicks") {
            let fluid = nbt
                .get_string("Fluid")
                .and_then(|name| Fluid::from_registry_key(name.trim_start_matches("minecraft:")));
            schematic
                .ticks
                .extend(read_tick(nbt, corner, fluid.map(TickTarget::Fluid)));
        }
        Ok(())
    }
}

pub fn read(mut nbt: NbtCompound) -> Result<Schematic, FileError> {
    let data_version = nbt
        .get_int("MinecraftDataVersion")
        .ok_or(FileError::Missing("MinecraftDataVersion"))?;
    check_data_version(data_version)?;
    let Some(NbtTag::Compound(regions)) = nbt.child_tags.remove("Regions") else {
        return Err(FileError::Missing("Regions"));
    };
    let mut lowest = Vector3::new(i32::MAX, i32::MAX, i32::MAX);
    let mut highest = Vector3::new(i32::MIN, i32::MIN, i32::MIN);
    let regions = regions
        .child_tags
        .into_values()
        .filter_map(|region| match region {
            NbtTag::Compound(region) => Some(region),
            _ => None,
        })
        .map(|region| {
            let region = Region::read(region)?;
            let end = region.corner + region.size;
            lowest = Vector3::new(
                lowest.x.min(region.corner.x),
                lowest.y.min(region.corner.y),
                lowest.z.min(region.corner.z),
            );
            highest = Vector3::new(
                highest.x.max(end.x),
                highest.y.max(end.y),
                highest.z.max(end.z),
            );
            Ok(region)
        })
        .collect::<Result<Vec<_>, FileError>>()?;
    if regions.is_empty() {
        return Err(FileError::Missing("Regions"));
    }
    let mut schematic = Schematic::new(highest - lowest);
    for region in regions {
        region.add_to(&mut schematic, lowest, data_version)?;
    }
    Ok(schematic)
}

/// The palette index of a block. Entries can start in one number and end in the next.
const fn entry(data: &[i64], bits: usize, index: usize) -> usize {
    let start = index * bits;
    let (word, shift) = (start / 64, start % 64);
    let low = data[word] as u64 >> shift;
    let value = if shift + bits > 64 {
        low | (data[word + 1] as u64) << (64 - shift)
    } else {
        low
    };
    (value & ((1 << bits) - 1)) as usize
}

fn read_position(nbt: Option<&NbtCompound>, name: &'static str) -> Result<Vector3<i32>, FileError> {
    let nbt = nbt.ok_or(FileError::Missing(name))?;
    let read = |key| nbt.get_int(key).ok_or(FileError::Missing(name));
    let position = Vector3::new(read("x")?, read("y")?, read("z")?);
    let is_near = |value: i32| value.unsigned_abs() <= MAX_DISTANCE.unsigned_abs();
    if !is_near(position.x) || !is_near(position.y) || !is_near(position.z) {
        return Err(FileError::Size);
    }
    Ok(position)
}

/// Reads the position of an entity.
pub fn read_vector(list: &[NbtTag]) -> Option<Vector3<f64>> {
    let [x, y, z] = list else {
        return None;
    };
    Some(Vector3::new(
        x.extract_double()?,
        y.extract_double()?,
        z.extract_double()?,
    ))
}

fn read_tick(
    nbt: &NbtCompound,
    corner: Vector3<i32>,
    target: Option<TickTarget>,
) -> Option<WaitingTick> {
    Some(WaitingTick {
        position: BlockPos(corner + read_position(Some(nbt), "position of a tick").ok()?),
        target: target?,
        delay: nbt.get_int("Time")?.max(0),
        priority: TickPriority::try_from(nbt.get_int("Priority")?).ok()?,
        order: nbt.get_long("SubTick").unwrap_or(0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Entries 1, 2, 3 and so on with 5 bits, as `LitematicaBitArray` packs them.
    #[test]
    fn entries_cross_numbers() {
        let mut data = [0u64; 2];
        let mut expected = Vec::new();
        for index in 0..25u64 {
            let value = (index + 1) % 32;
            let bits = u128::from(value) << (index * 5);
            data[0] |= bits as u64;
            data[1] |= (bits >> 64) as u64;
            expected.push(value as usize);
        }
        let data = data.map(|number| number as i64);
        let entries: Vec<_> = (0..25).map(|index| entry(&data, 5, index)).collect();
        assert_eq!(entries, expected);
    }
}
