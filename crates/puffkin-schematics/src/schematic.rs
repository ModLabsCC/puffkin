//! What every kind of schematic file is turned into.

use std::{
    collections::BTreeSet,
    io::{Cursor, Read},
};

use flate2::read::GzDecoder;
use puffkin_data::{Block, BlockStateId, fluid::Fluid};
use puffkin_datafix::{DataFixType, FixContext, update_block_palette, update_to_current};
use puffkin_nbt::{
    COMPOUND_ID,
    compound::NbtCompound,
    deserializer::{NbtReadHelper, NbtReadHelperJava},
    tag::NbtTag,
};
use puffkin_util::math::{position::BlockPos, vector3::Vector3};
use puffkin_world::{chunk::palette::BlockPalette, tick::TickPriority};
use rustc_hash::FxHashMap;
use thiserror::Error;

use crate::{litematic, sponge};

/// The most data a file may unpack to. A build with 74 million blocks has 93 MiB.
const MAX_FILE_SIZE: u64 = 512 * 1024 * 1024;
/// The most blocks of one region.
const MAX_VOLUME: i64 = 1 << 28;
/// Files from before this data version (Minecraft 1.13) have other blocks.
const FLATTENING: i32 = 1451;

/// Marks positions that keep the block of the world, as in structure files.
pub const KEEP: BlockStateId = Block::STRUCTURE_VOID.default_state.id;

#[derive(Debug, Error)]
pub enum FileError {
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Nbt(#[from] puffkin_nbt::Error),
    #[error("it has no {0}")]
    Missing(&'static str),
    #[error("its size is not possible")]
    Size,
    #[error("it has fewer blocks than its size says")]
    Incomplete,
    #[error("version {0} of this format is not supported")]
    Version(i32),
    #[error("it unpacks to more than {} MiB", MAX_FILE_SIZE / 1024 / 1024)]
    TooLarge,
    #[error("files from before Minecraft 1.13 are not supported")]
    BeforeFlattening,
    #[error("it is neither a litematic nor a Sponge schematic")]
    UnknownFormat,
}

/// Reads a file of any supported format.
pub fn read(file: impl Read) -> Result<Schematic, FileError> {
    let nbt = read_nbt(file)?;
    if nbt.has("Regions") {
        litematic::read(nbt)
    } else {
        sponge::read(nbt)
    }
}

fn read_nbt(file: impl Read) -> Result<NbtCompound, FileError> {
    let mut data = Vec::new();
    GzDecoder::new(file)
        .take(MAX_FILE_SIZE + 1)
        .read_to_end(&mut data)?;
    if data.len() as u64 > MAX_FILE_SIZE {
        return Err(FileError::TooLarge);
    }
    let mut reader = NbtReadHelperJava::new(Cursor::new(data.as_slice()));
    let id = reader.get_u8()?;
    if id != COMPOUND_ID {
        return Err(puffkin_nbt::Error::NoRootCompound(id).into());
    }
    reader.skip_string()?;
    // An array is never longer than the data it is read from.
    Ok(NbtCompound::deserialize_content_depth(
        &mut reader,
        0,
        data.len(),
    )?)
}

/// Fails for files with blocks from before Minecraft 1.13.
pub const fn check_data_version(data_version: i32) -> Result<(), FileError> {
    if data_version < FLATTENING {
        return Err(FileError::BeforeFlattening);
    }
    Ok(())
}

/// The compounds of a list.
pub fn compounds<'a>(nbt: &'a NbtCompound, key: &str) -> impl Iterator<Item = &'a NbtCompound> {
    nbt.get_list(key)
        .unwrap_or_default()
        .iter()
        .filter_map(NbtTag::extract_compound)
}

/// A block or fluid tick that was waiting when the file was made.
pub struct WaitingTick {
    pub position: BlockPos,
    pub target: TickTarget,
    pub delay: i32,
    pub priority: TickPriority,
    /// Earlier ones have a lower number.
    pub order: i64,
}

#[derive(Clone, Copy)]
pub enum TickTarget {
    Block(&'static Block),
    Fluid(&'static Fluid),
}

/// A build with everything in it. Its lowest corner is at 0, 0, 0.
#[derive(Default)]
pub struct Schematic {
    pub size: Vector3<i32>,
    /// By the position of the section. A missing one keeps the blocks of the world.
    sections: FxHashMap<Vector3<i32>, BlockPalette>,
    /// Data with an id, for the current version.
    pub block_entities: Vec<(BlockPos, NbtCompound)>,
    pub entities: Vec<(Vector3<f64>, NbtCompound)>,
    pub ticks: Vec<WaitingTick>,
    /// Blocks this version of Minecraft does not have. They are left out.
    pub unknown_blocks: BTreeSet<String>,
}

const fn section_of(position: Vector3<i32>) -> Vector3<i32> {
    Vector3::new(position.x >> 4, position.y >> 4, position.z >> 4)
}

impl Schematic {
    pub fn new(size: Vector3<i32>) -> Self {
        Self {
            size,
            ..Self::default()
        }
    }

    /// The positions of the sections with blocks.
    pub fn sections(&self) -> impl Iterator<Item = Vector3<i32>> {
        self.sections.keys().copied()
    }

    pub fn section(&self, position: Vector3<i32>) -> Option<&BlockPalette> {
        self.sections.get(&position)
    }

    pub fn set_block(&mut self, position: BlockPos, state: BlockStateId) {
        let Vector3 { x, y, z } = position.0;
        self.sections
            .entry(section_of(position.0))
            .or_insert(BlockPalette::Homogeneous(KEEP))
            .set(
                (x & 15) as usize,
                (y & 15) as usize,
                (z & 15) as usize,
                state,
            );
    }

    /// Adds a box of blocks. `state` gets the index of a block in it, `x` first, then `z`.
    pub fn set_blocks(
        &mut self,
        corner: Vector3<i32>,
        size: Vector3<i32>,
        state: impl Fn(usize) -> BlockStateId,
    ) {
        let last = corner + size - Vector3::new(1, 1, 1);
        let (first_section, last_section) = (section_of(corner), section_of(last));
        for y in first_section.y..=last_section.y {
            for z in first_section.z..=last_section.z {
                for x in first_section.x..=last_section.x {
                    let section = Vector3::new(x, y, z);
                    let blocks = self
                        .sections
                        .entry(section)
                        .or_insert(BlockPalette::Homogeneous(KEEP));
                    let start = |section: i32, corner: i32| (section * 16).max(corner);
                    let end = |section: i32, last: i32| (section * 16 + 15).min(last);
                    for y in start(y, corner.y)..=end(y, last.y) {
                        for z in start(z, corner.z)..=end(z, last.z) {
                            let row =
                                (y - corner.y) as usize * size.z as usize + (z - corner.z) as usize;
                            for x in start(x, corner.x)..=end(x, last.x) {
                                let state = state(row * size.x as usize + (x - corner.x) as usize);
                                if state != KEEP {
                                    blocks.set(
                                        (x & 15) as usize,
                                        (y & 15) as usize,
                                        (z & 15) as usize,
                                        state,
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
        self.sections.retain(
            |_, blocks| !matches!(blocks, BlockPalette::Homogeneous(state) if *state == KEEP),
        );
    }

    /// Turns the palette of a file into blocks. Unknown ones keep the block of the world.
    pub fn read_palette(&mut self, palette: Vec<NbtTag>, data_version: i32) -> Vec<BlockStateId> {
        update_block_palette(palette, data_version)
            .iter()
            .map(|entry| {
                let entry = entry.extract_compound();
                let name = entry
                    .and_then(|entry| entry.get_string("id").or_else(|| entry.get_string("Name")))
                    .unwrap_or_default();
                let Some(block) = Block::from_name(name) else {
                    self.unknown_blocks.insert(name.to_string());
                    return KEEP;
                };
                let properties = entry.and_then(|entry| {
                    entry
                        .get_compound("properties")
                        .or_else(|| entry.get_compound("Properties"))
                });
                properties
                    .into_iter()
                    .flat_map(|properties| &properties.child_tags)
                    .filter_map(|(key, value)| {
                        block.parse_property(key, value.extract_string()?).ok()
                    })
                    .fold(block.default_state.id, |state, property| {
                        block.with_property(state, property).unwrap_or(state)
                    })
            })
            .collect()
    }

    /// Adds the data of a block entity from a file.
    pub fn add_block_entity(
        &mut self,
        position: Vector3<i32>,
        mut nbt: NbtCompound,
        data_version: i32,
    ) {
        let context = FixContext::default();
        update_to_current(DataFixType::BlockEntity, &mut nbt, data_version, &context);
        self.block_entities.push((BlockPos(position), nbt));
    }

    /// Adds an entity from a file.
    pub fn add_entity(&mut self, position: Vector3<f64>, mut nbt: NbtCompound, data_version: i32) {
        // Nobody can load a player, and the position decides where the rest goes.
        if nbt.get_string("id") == Some("minecraft:player") || !position.is_finite() {
            return;
        }
        let context = FixContext::default();
        update_to_current(DataFixType::Entity, &mut nbt, data_version, &context);
        self.entities.push((position, nbt));
    }
}

/// Whether a stored state replaces the block of the world.
pub fn replaces_world(state: BlockStateId) -> bool {
    state != KEEP
}

/// The number of blocks in a box.
pub fn volume(size: Vector3<i32>) -> Result<usize, FileError> {
    let Vector3 { x, y, z } = size;
    if x < 1 || y < 1 || z < 1 {
        return Err(FileError::Size);
    }
    i64::from(x)
        .checked_mul(i64::from(y))
        .and_then(|area| area.checked_mul(i64::from(z)))
        .filter(|volume| *volume <= MAX_VOLUME)
        .map(|volume| volume as usize)
        .ok_or(FileError::Size)
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use flate2::{Compression, write::GzEncoder};
    use puffkin_nbt::Nbt;

    use super::*;

    fn compound(entries: impl IntoIterator<Item = (&'static str, NbtTag)>) -> NbtTag {
        let mut nbt = NbtCompound::new();
        for (key, value) in entries {
            nbt.put(key, value);
        }
        NbtTag::Compound(nbt)
    }

    fn position(x: i32, y: i32, z: i32) -> NbtTag {
        compound([
            ("x", NbtTag::Int(x)),
            ("y", NbtTag::Int(y)),
            ("z", NbtTag::Int(z)),
        ])
    }

    fn vector(x: f64, y: f64, z: f64) -> NbtTag {
        NbtTag::List(vec![x.into(), y.into(), z.into()])
    }

    fn read_root(root: NbtTag) -> Result<Schematic, FileError> {
        let NbtTag::Compound(root) = root else {
            panic!("not a compound");
        };
        let mut file = GzEncoder::new(Vec::new(), Compression::fast());
        file.write_all(&Nbt::new(String::new(), root).write())
            .unwrap();
        read(file.finish().unwrap().as_slice())
    }

    fn block(schematic: &Schematic, x: i32, y: i32, z: i32) -> BlockStateId {
        let blocks = schematic.section(section_of(Vector3::new(x, y, z)));
        blocks.map_or(KEEP, |blocks| {
            blocks.get((x & 15) as usize, (y & 15) as usize, (z & 15) as usize)
        })
    }

    fn hopper(facing: &str) -> BlockStateId {
        let facing = Block::HOPPER.parse_property("facing", facing).unwrap();
        Block::HOPPER
            .with_property(Block::HOPPER.default_state.id, facing)
            .unwrap()
    }

    /// Two regions, the second one selected from its highest corner to its lowest.
    #[test]
    fn litematics_keep_their_regions_apart() {
        let palette = NbtTag::List(vec![
            compound([("Name", "minecraft:air".into())]),
            compound([
                ("Name", "minecraft:hopper".into()),
                ("Properties", compound([("facing", "west".into())])),
            ]),
            // Called short grass since 1.20.3
            compound([("Name", "minecraft:grass".into())]),
            compound([("Name", "other:block".into())]),
        ]);
        let hopper_data = compound([
            ("id", "minecraft:hopper".into()),
            ("x", NbtTag::Int(1)),
            ("y", NbtTag::Int(0)),
            ("z", NbtTag::Int(0)),
            ("TransferCooldown", NbtTag::Int(5)),
        ]);
        let tick = compound([
            ("Block", "minecraft:hopper".into()),
            ("Priority", NbtTag::Int(-1)),
            ("SubTick", NbtTag::Long(7)),
            ("Time", NbtTag::Int(3)),
            ("x", NbtTag::Int(1)),
            ("y", NbtTag::Int(0)),
            ("z", NbtTag::Int(0)),
        ]);
        let first = compound([
            ("Position", position(10, 0, 0)),
            ("Size", position(2, 1, 2)),
            ("BlockStatePalette", palette.clone()),
            // Air, hopper, grass and the unknown block with two bits each
            ("BlockStates", NbtTag::LongArray(vec![0b11_10_01_00])),
            ("TileEntities", NbtTag::List(vec![hopper_data])),
            ("PendingBlockTicks", NbtTag::List(vec![tick])),
        ]);
        let item = compound([
            ("id", "minecraft:item".into()),
            ("Pos", vector(-0.5, 0.0, 0.5)),
        ]);
        let second = compound([
            ("Position", position(1, 3, 5)),
            ("Size", position(-2, -2, 1)),
            ("BlockStatePalette", palette),
            ("BlockStates", NbtTag::LongArray(vec![0b00_01_00_00])),
            ("Entities", NbtTag::List(vec![item])),
        ]);
        let schematic = read_root(compound([
            ("MinecraftDataVersion", NbtTag::Int(3465)),
            ("Regions", compound([("a", first), ("b", second)])),
        ]))
        .unwrap();

        // From 0, 0, 0 to 11, 3, 5
        assert_eq!(schematic.size, Vector3::new(12, 4, 6));
        assert_eq!(block(&schematic, 10, 0, 0), BlockStateId::AIR);
        assert_eq!(block(&schematic, 11, 0, 0), hopper("west"));
        assert_eq!(
            block(&schematic, 10, 0, 1),
            Block::SHORT_GRASS.default_state.id
        );
        // Unknown blocks and those between the regions leave the world alone.
        assert_eq!(block(&schematic, 11, 0, 1), KEEP);
        assert!(schematic.unknown_blocks.iter().eq(["other:block"]));
        assert_eq!(block(&schematic, 5, 0, 0), KEEP);
        assert_eq!(block(&schematic, 0, 3, 5), hopper("west"));

        let (at, data) = &schematic.block_entities[0];
        assert_eq!(*at, BlockPos::new(11, 0, 0));
        assert_eq!(data.get_int("TransferCooldown"), Some(5));
        let tick = &schematic.ticks[0];
        assert_eq!((tick.position, tick.delay), (BlockPos::new(11, 0, 0), 3));
        assert_eq!(tick.priority, TickPriority::High);
        // Entities count from the corner that was selected first.
        assert_eq!(schematic.entities[0].0, Vector3::new(0.5, 3.0, 5.5));
    }

    #[test]
    fn sponge_files_of_all_versions_are_the_same() {
        let palette = || {
            compound([
                ("minecraft:air", NbtTag::Int(0)),
                (
                    "minecraft:hopper[enabled=true,facing=west]",
                    NbtTag::Int(200),
                ),
            ])
        };
        // 200 takes two bytes.
        let data = || NbtTag::ByteArray([0, 0xC8, 1, 0, 0].map(|byte: u8| byte as i8).into());
        let at = || NbtTag::IntArray(vec![1, 0, 0]);
        let size = || {
            [
                ("Width", NbtTag::Short(2)),
                ("Height", NbtTag::Short(1)),
                ("Length", NbtTag::Short(2)),
                ("Offset", NbtTag::IntArray(vec![-10, 5, 100])),
                ("DataVersion", NbtTag::Int(3953)),
            ]
        };
        let old = |version: i32, list| {
            let hopper = compound([
                ("Id", "minecraft:hopper".into()),
                ("Pos", at()),
                ("TransferCooldown", NbtTag::Int(5)),
            ]);
            let item = compound([
                ("Id", "minecraft:item".into()),
                ("Pos", vector(-9.5, 5.0, 100.5)),
            ]);
            compound(size().into_iter().chain([
                ("Version", NbtTag::Int(version)),
                ("Palette", palette()),
                ("BlockData", data()),
                (list, NbtTag::List(vec![hopper])),
                ("Entities", NbtTag::List(vec![item])),
            ]))
        };
        let data_of_hopper = compound([
            ("Id", "minecraft:hopper".into()),
            ("Pos", at()),
            ("Data", compound([("TransferCooldown", NbtTag::Int(5))])),
        ]);
        let item = compound([
            ("Id", "minecraft:item".into()),
            ("Pos", vector(0.5, 0.0, 0.5)),
            ("Data", compound([])),
        ]);
        let blocks = compound([
            ("Palette", palette()),
            ("Data", data()),
            ("BlockEntities", NbtTag::List(vec![data_of_hopper])),
        ]);
        let new = compound(size().into_iter().chain([
            ("Version", NbtTag::Int(3)),
            ("Blocks", blocks),
            ("Entities", NbtTag::List(vec![item])),
        ]));
        for root in [
            old(1, "TileEntities"),
            old(2, "BlockEntities"),
            compound([("Schematic", new)]),
        ] {
            let schematic = read_root(root).unwrap();
            assert_eq!(schematic.size, Vector3::new(2, 1, 2));
            assert_eq!(block(&schematic, 1, 0, 0), hopper("west"));
            assert_eq!(block(&schematic, 1, 0, 1), BlockStateId::AIR);
            let (at, data) = &schematic.block_entities[0];
            assert_eq!(*at, BlockPos::new(1, 0, 0));
            assert_eq!(data.get_string("id"), Some("minecraft:hopper"));
            assert_eq!(data.get_int("TransferCooldown"), Some(5));
            assert_eq!(schematic.entities[0].0, Vector3::new(0.5, 0.0, 0.5));
        }
    }

    #[test]
    fn broken_files_are_errors() {
        let region = |size, blocks| {
            compound([
                ("Position", position(0, 0, 0)),
                ("Size", size),
                (
                    "BlockStatePalette",
                    NbtTag::List(vec![compound([("Name", "minecraft:air".into())])]),
                ),
                ("BlockStates", NbtTag::LongArray(blocks)),
            ])
        };
        let file = |version: i32, region| {
            compound([
                ("MinecraftDataVersion", NbtTag::Int(version)),
                ("Regions", compound([("a", region)])),
            ])
        };
        let error = |root| read_root(root).err().unwrap();
        let missing = error(file(3953, region(position(5, 5, 5), vec![0])));
        assert!(matches!(missing, FileError::Incomplete));
        let empty = error(file(3953, region(position(5, 0, 5), vec![0])));
        assert!(matches!(empty, FileError::Size));
        let huge = position(20_000_000, 20_000_000, 20_000_000);
        assert!(matches!(
            error(file(3953, region(huge, vec![0]))),
            FileError::Size
        ));
        let old = error(file(1343, region(position(1, 1, 1), vec![0])));
        assert!(matches!(old, FileError::BeforeFlattening));
        assert!(matches!(error(compound([])), FileError::UnknownFormat));
        assert!(read([1, 2, 3].as_slice()).is_err());
    }
}
