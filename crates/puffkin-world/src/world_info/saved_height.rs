//! The height that the chunks of a dimension have been saved with.
//!
//! A data pack can change the height of a dimension type at any time. Chunks of another height
//! would lose blocks or not fit together, so a world keeps the height that it started with.

use std::{
    ops::Range,
    path::{Path, PathBuf},
    time::SystemTime,
};

use puffkin_data::dimension::Dimension;
use puffkin_nbt::{NbtCompound, tag::NbtTag};
use puffkin_util::math::vector2::Vector2;
use tracing::warn;

use super::{
    WorldInfoError,
    data_files::{read_saved_data, write_saved_data},
};
use crate::chunk::{
    ChunkData,
    format::{
        anvil::{AnvilRegion, CHUNK_COUNT, REGION_SIZE},
        linear::LinearV2File,
        pump::{PUMP_CHUNK_MAGIC, PumpFile},
    },
    io::{
        RegionFile,
        converter::{RegionFormat, parse_region_file_name},
    },
};

const FILE: &str = "puffkin_dimension_height.dat";
/// Regions that are looked at in a world without the file. The newest have the newest chunks.
const MAX_REGIONS: usize = 32;

/// From the lowest block of the saved chunks in `dimension_folder` to the one above the highest.
/// None if there are no chunks yet, so that the world can still have any height.
#[must_use]
pub fn read(dimension_folder: &Path) -> Option<Range<i32>> {
    let mut regions = regions(&dimension_folder.join("region"));
    regions.sort_unstable_by_key(|region| std::cmp::Reverse(region.modified));
    let mut heights = regions.iter().filter_map(Region::height);
    let first = heights.next()?;

    match read_saved_data(dimension_folder, FILE) {
        Ok(Some(data)) => {
            if let (Some(min_y), Some(height)) = (data.get_int("min_y"), data.get_int("height")) {
                return Some(min_y..min_y + height);
            }
            warn!("{FILE} in {} is incomplete", dimension_folder.display());
        }
        Ok(None) => {}
        Err(error) => warn!(
            "Failed to read {FILE} in {}: {error}",
            dimension_folder.display()
        ),
    }
    // A vanilla world can have chunks of several heights.
    let all = heights.take(MAX_REGIONS - 1).fold(first, |all, height| {
        all.start.min(height.start)..all.end.max(height.end)
    });
    Some(all)
}

/// Remembers that the chunks in `dimension_folder` have the height of `dimension`.
pub fn write(dimension_folder: &Path, dimension: &Dimension) -> Result<(), WorldInfoError> {
    let mut data = NbtCompound::new();
    data.put_int("min_y", dimension.min_y);
    data.put_int("height", dimension.height);
    if read_saved_data(dimension_folder, FILE).is_ok_and(|saved| saved.as_ref() == Some(&data)) {
        return Ok(());
    }
    write_saved_data(dimension_folder, FILE, data)
}

struct Region {
    path: PathBuf,
    pos: Vector2<i32>,
    format: RegionFormat,
    modified: Option<SystemTime>,
}

fn regions(folder: &Path) -> Vec<Region> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let (pos, format) = parse_region_file_name(entry.file_name().to_str()?)?;
            Some(Region {
                path: entry.path(),
                pos,
                format,
                modified: entry.metadata().and_then(|data| data.modified()).ok(),
            })
        })
        .collect()
}

impl Region {
    /// The height of the first chunk that can be read.
    fn height(&self) -> Option<Range<i32>> {
        match self.format {
            RegionFormat::Anvil => self.height_in::<AnvilRegion>(),
            RegionFormat::Linear => self.height_in::<LinearV2File>(),
            RegionFormat::Pump => self.height_in::<PumpFile>(),
        }
    }

    fn height_in<File: RegionFile>(&self) -> Option<Range<i32>> {
        let file = File::open(&self.path, self.pos).ok()?;
        (0..CHUNK_COUNT).find_map(|index| {
            let chunk = File::decode_chunk(file.read_chunk(index).ok()??).ok()?;
            let pos = Vector2::new(
                self.pos.x * REGION_SIZE as i32 + (index % REGION_SIZE) as i32,
                self.pos.y * REGION_SIZE as i32 + (index / REGION_SIZE) as i32,
            );
            chunk_height(&chunk, pos)
        })
    }
}

fn chunk_height(chunk: &[u8], pos: Vector2<i32>) -> Option<Range<i32>> {
    if chunk.starts_with(&PUMP_CHUNK_MAGIC) {
        let sections = ChunkData::from_bytes_offline(chunk, pos).ok()?.section;
        let height = sections.count as i32 * 16;
        return (height > 0).then(|| sections.min_y..sections.min_y + height);
    }
    // Vanilla also saves the light above and below the world, in sections without blocks.
    let root = ChunkData::read_nbt(chunk).ok()?;
    let sections = root.get_list("sections")?.iter().filter_map(|section| {
        let NbtTag::Compound(section) = section else {
            return None;
        };
        section.get_compound("block_states")?;
        section.get_byte("Y").map(i32::from)
    });
    let (lowest, highest) = sections.fold((i32::MAX, i32::MIN), |(lowest, highest), y| {
        (lowest.min(y), highest.max(y))
    });
    (lowest <= highest).then(|| lowest * 16..(highest + 1) * 16)
}
