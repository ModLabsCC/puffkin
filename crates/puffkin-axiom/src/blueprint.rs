//! Blueprints as files and in packets.

use std::{
    error::Error,
    io::{self, Cursor, Read},
};

use puffkin_data::{Block, BlockStateId};
use puffkin_datafix::{CURRENT_DATA_VERSION, DataFixType, FixContext, update_to_current};
use puffkin_nbt::{
    Nbt,
    compound::NbtCompound,
    deserializer::NbtReadHelperJava,
    nbt_compress::{read_gzip_compound_tag, write_gzip_compound_tag_to_bytes},
    tag::NbtTag,
};
use puffkin_protocol::{
    VarInt,
    ser::{NetworkReadExt, NetworkReadSliceExt, NetworkWriteExt, ReadingError, WritingError},
};
use puffkin_util::math::{position::BlockPos, vector3::Vector3};
use puffkin_world::{
    chunk::palette::BlockPalette,
    generation::structure::template::{BlockStateResolver, PaletteEntry},
};
use rustc_hash::FxHashMap;

use crate::{
    block_entity::{CompressedBlockEntity, block_entity_id, compress_for, without_metadata},
    player::MAX_NAME_LENGTH,
    protocol::ClientVersion,
    wire::{ClientBlocks, SectionBlocks, read_length, read_list, write_bytes},
};

const MAGIC: i32 = 0x0AE5_BB36;

/// `BlueprintHeader.CURRENT_VERSION`.
pub const VERSION: i32 = 2;

/// Up to this version, structure void stood for blocks that are left alone. Now void air does.
const LAST_STRUCTURE_VOID_VERSION: i32 = 1;

/// The least bits per block in files.
const MIN_FILE_BITS: u8 = 4;

/// The largest part of a file. [`read_gzip_compound_tag`] has the same limit.
const MAX_PART_SIZE: u64 = 64 * 1024 * 1024;
/// The most data of block entities one player can upload at once.
const MAX_BLOCK_ENTITY_SIZE: usize = 32 * 1024 * 1024;

const MAX_TAGS: usize = 1024;

pub type FileResult<T> = Result<T, Box<dyn Error + Send + Sync>>;

/// What packets with blueprints consist of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Layout {
    /// Axiom 1.5 to 4.1: a header, blocks and block entities.
    Blocks,
    /// Axiom 4.2 to 4.9, with entities and whether there is air.
    Entities,
    /// Since Axiom 5, with the version in front.
    Versioned,
}

impl Layout {
    pub const EVERY: [Self; 3] = [Self::Blocks, Self::Entities, Self::Versioned];
}

/// What players see in the list of blueprints.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Header {
    name: String,
    author: String,
    tags: Vec<String>,
    block_count: i32,
    contains_air: bool,
    /// A picture as PNG.
    thumbnail: Vec<u8>,
}

impl Header {
    /// `RawBlueprint.writeHeader`.
    pub fn write(&self, data: &mut Vec<u8>, layout: Layout) -> Result<(), WritingError> {
        if layout >= Layout::Versioned {
            data.write_var_int(&VarInt(VERSION))?;
        }
        data.write_string(&self.name)?;
        data.write_string(&self.author)?;
        data.write_var_int(&VarInt(self.tags.len() as i32))?;
        for tag in &self.tags {
            data.write_string(tag)?;
        }
        data.write_i32_be(self.block_count)?;
        if layout >= Layout::Entities {
            data.write_bool(self.contains_air)?;
        }
        write_bytes(data, &self.thumbnail)
    }

    fn read(reader: &mut &[u8], layout: Layout) -> Result<Self, ReadingError> {
        if layout >= Layout::Versioned {
            reader.get_var_int()?; // Clients only send the current version
        }
        let string = |reader: &mut &[u8]| {
            let string = reader.get_str_bounded(MAX_NAME_LENGTH)?;
            Ok::<_, ReadingError>(string.into_string())
        };
        Ok(Self {
            name: string(reader)?,
            author: string(reader)?,
            tags: read_list(reader, MAX_TAGS, string)?,
            block_count: reader.get_i32_be()?,
            contains_air: layout >= Layout::Entities && reader.get_bool()?,
            thumbnail: {
                let length = read_length(reader, reader.len())?;
                reader.read_slice_borrowed(length)?.to_vec()
            },
        })
    }

    /// Reads the start of a file. Also returns the version of the blueprint.
    pub fn read_file(file: &mut impl Read) -> FileResult<(Self, i32)> {
        if read_i32(file)? != MAGIC {
            return Err("not a blueprint".into());
        }
        let nbt = read_part(file)?;
        let nbt = Nbt::read(&mut NbtReadHelperJava::new(Cursor::new(nbt)))?.root_tag;
        let string = |key| nbt.get_string(key).unwrap_or_default().to_string();
        let tags = nbt.get_list("Tags").unwrap_or_default();
        let header = Self {
            name: string("Name"),
            author: string("Author"),
            tags: tags
                .iter()
                .filter_map(|tag| Some(tag.extract_string()?.to_string()))
                .collect(),
            block_count: nbt.get_int("BlockCount").unwrap_or(0),
            contains_air: nbt.get_bool("ContainsAir").unwrap_or(false),
            thumbnail: read_part(file)?,
        };
        Ok((header, nbt.get_int("Version").unwrap_or(0)))
    }

    fn write_file(self, file: &mut Vec<u8>) -> FileResult<()> {
        file.write_i32_be(MAGIC)?;
        let tags = self.tags.iter().map(|tag| tag.as_str().into()).collect();
        let mut nbt = NbtCompound::new();
        nbt.put_int("Version", VERSION);
        nbt.put_string("Name", self.name);
        nbt.put_string("Author", self.author);
        nbt.put_list("Tags", tags);
        nbt.put_float("ThumbnailYaw", 0.0);
        nbt.put_float("ThumbnailPitch", 0.0);
        nbt.put_bool("LockedThumbnail", true);
        nbt.put_int("BlockCount", self.block_count);
        nbt.put_bool("ContainsAir", self.contains_air);
        write_part(file, &Nbt::new(String::new(), nbt).try_write()?)?;
        write_part(file, &self.thumbnail)
    }
}

fn read_i32(file: &mut impl Read) -> io::Result<i32> {
    let mut bytes = [0; 4];
    file.read_exact(&mut bytes)?;
    Ok(i32::from_be_bytes(bytes))
}

/// Reads bytes with their length in front.
fn read_part(file: &mut impl Read) -> FileResult<Vec<u8>> {
    let length = u64::try_from(read_i32(file)?)?;
    if length > MAX_PART_SIZE {
        return Err(format!("a part with {length} bytes is too large").into());
    }
    let mut part = Vec::new();
    file.take(length).read_to_end(&mut part)?;
    if part.len() as u64 != length {
        return Err("the file is incomplete".into());
    }
    Ok(part)
}

fn write_part(file: &mut Vec<u8>, part: &[u8]) -> FileResult<()> {
    file.write_i32_be(i32::try_from(part.len())?)?;
    file.write_slice(part)?;
    Ok(())
}

/// `RawBlueprint`.
pub struct Blueprint {
    header: Header,
    /// The blocks by the position of their section. Void air stands for blocks that are left
    /// alone.
    sections: FxHashMap<Vector3<i32>, BlockPalette>,
    block_entities: Vec<(BlockPos, CompressedBlockEntity)>,
    entities: Vec<NbtCompound>,
}

impl Blueprint {
    /// Block entities and entities stay the way the client stores them.
    pub fn read(reader: &mut &[u8], blocks: &ClientBlocks) -> Result<Self, ReadingError> {
        let layout = blocks.client().blueprints;
        let header = Header::read(reader, layout)?;
        let sections = read_list(reader, reader.len(), |reader| {
            let section = BlockPos::from_i64(reader.get_i64_be()?).0;
            let mut palette = BlockPalette::Homogeneous(Block::VOID_AIR.default_state.id);
            for (index, state) in SectionBlocks::read(reader, blocks)?.iter() {
                palette.set(index & 15, index >> 8, index >> 4 & 15, state);
            }
            Ok((section, palette))
        })?;
        let block_entities = read_list(reader, reader.len(), |reader| {
            let position = BlockPos::from_i64(reader.get_i64_be()?);
            Ok((position, CompressedBlockEntity::read(reader)?))
        })?;
        let entities = if layout >= Layout::Entities {
            read_list(reader, reader.len(), |reader| {
                let nbt = reader.get_compound_nbt(&blocks.version())?;
                Ok(nbt.unwrap_or_default())
            })?
        } else {
            Vec::new()
        };
        Ok(Self {
            header,
            sections: sections.into_iter().collect(),
            block_entities,
            entities,
        })
    }

    /// Writes a blueprint from [`Self::read_file`].
    pub fn write(&self, data: &mut Vec<u8>, blocks: &ClientBlocks) -> Result<(), WritingError> {
        let client = blocks.client();
        self.header.write(data, client.blueprints)?;
        data.write_var_int(&VarInt(self.sections.len() as i32))?;
        for (section, palette) in &self.sections {
            data.write_i64_be(BlockPos(*section).as_long())?;
            blocks.write_section_with_gaps(data, palette)?;
        }
        if client.has_current_data() {
            data.write_var_int(&VarInt(self.block_entities.len() as i32))?;
            for (position, block_entity) in &self.block_entities {
                data.write_i64_be(position.as_long())?;
                block_entity.write(data)?;
            }
        } else {
            let block_entities: Vec<_> = self
                .block_entities
                .iter()
                .filter_map(|(position, data)| {
                    let nbt = self.block_entity_nbt(position, data)?;
                    Some((position, compress_for(client, nbt)?))
                })
                .collect();
            data.write_var_int(&VarInt(block_entities.len() as i32))?;
            for (position, block_entity) in &block_entities {
                data.write_i64_be(position.as_long())?;
                block_entity.write(data)?;
            }
        }
        if client.blueprints >= Layout::Entities {
            data.write_var_int(&VarInt(self.entities.len() as i32))?;
            for entity in &self.entities {
                let mut entity = entity.clone();
                client.downgrade(DataFixType::Entity, &mut entity);
                data.write_compound_nbt_with_version(Some(&entity), &client.minecraft)?;
            }
        }
        Ok(())
    }

    /// The data of a block entity with its id. `None` if it is broken or the block has none.
    fn block_entity_nbt(
        &self,
        position: &BlockPos,
        data: &CompressedBlockEntity,
    ) -> Option<NbtCompound> {
        let id = self.state(position).and_then(block_entity_id)?;
        let mut nbt = data.decompress(false)?;
        nbt.put_string("id", id);
        Some(nbt)
    }

    fn state(&self, position: &BlockPos) -> Option<BlockStateId> {
        let BlockPos(Vector3 { x, y, z }) = *position;
        let palette = self.sections.get(&Vector3::new(x >> 4, y >> 4, z >> 4))?;
        Some(palette.get((x & 15) as usize, (y & 15) as usize, (z & 15) as usize))
    }

    /// `BlueprintIo.readRawBlueprint`.
    pub fn read_file(file: &mut impl Read) -> FileResult<Self> {
        let (header, version) = Header::read_file(file)?;
        let mut nbt = read_gzip_compound_tag(Cursor::new(read_part(file)?))?;
        let data_version = match nbt.get_int("DataVersion").unwrap_or(0) {
            0 => CURRENT_DATA_VERSION,
            version => version,
        };
        let context = FixContext::default();
        update_to_current(DataFixType::EntityChunk, &mut nbt, data_version, &context);
        update_blocks(&mut nbt, data_version);

        let mut blueprint = Self {
            header,
            sections: FxHashMap::default(),
            block_entities: Vec::new(),
            entities: Vec::new(),
        };
        for section in compounds(&nbt, "BlockRegion") {
            let coordinate = |key| section.get_int(key).unwrap_or(0);
            let position = Vector3::new(coordinate("X"), coordinate("Y"), coordinate("Z"));
            if let Some(blocks) = section.get_compound("BlockStates") {
                blueprint
                    .sections
                    .insert(position, read_blocks(blocks, version));
            }
        }
        for block_entity in compounds(&nbt, "BlockEntities") {
            let mut block_entity = block_entity.clone();
            update_to_current(
                DataFixType::BlockEntity,
                &mut block_entity,
                data_version,
                &context,
            );
            let coordinate = |key| block_entity.get_int(key).unwrap_or(0);
            let position = BlockPos::new(coordinate("x"), coordinate("y"), coordinate("z"));
            if blueprint
                .state(&position)
                .is_some_and(|state| state.to_block().has_block_entity())
                && let Some(data) = CompressedBlockEntity::compress(without_metadata(block_entity))
            {
                blueprint.block_entities.push((position, data));
            }
        }
        blueprint.entities = compounds(&nbt, "Entities").cloned().collect();
        Ok(blueprint)
    }

    /// `BlueprintIo.writeRaw` for a blueprint from this client.
    pub fn write_file(mut self, client: ClientVersion) -> FileResult<Vec<u8>> {
        let mut sections = Vec::with_capacity(self.sections.len());
        for (position, palette) in &self.sections {
            let mut section = NbtCompound::new();
            section.put_int("X", position.x);
            section.put_int("Y", position.y);
            section.put_int("Z", position.z);
            section.put_compound("BlockStates", write_blocks(palette));
            sections.push(NbtTag::Compound(section));
        }
        let mut size = 0;
        let mut block_entities = Vec::new();
        for (position, data) in &self.block_entities {
            let Some(mut nbt) = self.block_entity_nbt(position, data) else {
                continue;
            };
            size += data.size();
            if size > MAX_BLOCK_ENTITY_SIZE {
                return Err("the block entities are too large".into());
            }
            nbt.put_int("x", position.0.x);
            nbt.put_int("y", position.0.y);
            nbt.put_int("z", position.0.z);
            client.upgrade(DataFixType::BlockEntity, &mut nbt);
            block_entities.push(NbtTag::Compound(nbt));
        }
        for entity in &mut self.entities {
            client.upgrade(DataFixType::Entity, entity);
        }
        let entities = self.entities.into_iter().map(NbtTag::Compound).collect();
        let mut nbt = NbtCompound::new();
        nbt.put_int("DataVersion", CURRENT_DATA_VERSION);
        nbt.put_list("BlockRegion", sections);
        nbt.put_list("BlockEntities", block_entities);
        nbt.put_list("Entities", entities);

        let mut file = Vec::new();
        self.header.write_file(&mut file)?;
        write_part(&mut file, &write_gzip_compound_tag_to_bytes(nbt)?)?;
        Ok(file)
    }
}

fn compounds<'a>(nbt: &'a NbtCompound, key: &str) -> impl Iterator<Item = &'a NbtCompound> {
    let list = nbt.get_list(key).unwrap_or_default();
    list.iter().filter_map(NbtTag::extract_compound)
}

/// Upgrades the blocks of a file, which are stored like those of a chunk.
fn update_blocks(nbt: &mut NbtCompound, data_version: i32) {
    let Some(NbtTag::List(sections)) = nbt.child_tags.get_mut("BlockRegion") else {
        return;
    };
    for section in sections {
        let NbtTag::Compound(section) = section else {
            continue;
        };
        let Some(blocks) = section.child_tags.remove("BlockStates") else {
            continue;
        };
        let mut chunk_section = NbtCompound::new();
        chunk_section.put("block_states", blocks);
        let mut chunk = NbtCompound::new();
        chunk.put_list("sections", vec![NbtTag::Compound(chunk_section)]);
        let context = FixContext::default();
        update_to_current(DataFixType::Chunk, &mut chunk, data_version, &context);
        let blocks = compounds(&chunk, "sections").next();
        if let Some(blocks) = blocks.and_then(|section| section.get_compound("block_states")) {
            section.put_compound("BlockStates", blocks.clone());
        }
    }
}

fn read_blocks(blocks: &NbtCompound, version: i32) -> BlockPalette {
    let void_air = Block::VOID_AIR.default_state.id;
    let palette: Vec<_> = blocks
        .get_list("palette")
        .unwrap_or_default()
        .iter()
        .map(|entry| match BlockStateResolver::from_nbt(entry) {
            Some(state)
                if version > LAST_STRUCTURE_VOID_VERSION
                    || state.id != Block::STRUCTURE_VOID.default_state.id =>
            {
                state.id
            }
            // Nothing is better than another block.
            _ => void_air,
        })
        .collect();
    if palette.is_empty() {
        return BlockPalette::Homogeneous(void_air);
    }
    let data = blocks.get_long_array("data").unwrap_or_default();
    BlockPalette::from_palette_and_packed_data(&palette, data, MIN_FILE_BITS)
}

fn write_blocks(blocks: &BlockPalette) -> NbtCompound {
    let mut states: Vec<_> = blocks.iter().collect();
    states.sort_unstable();
    states.dedup();
    let bits = puffkin_util::encompassing_bits(states.len()).max(MIN_FILE_BITS);
    let (palette, data) = blocks.to_palette_and_packed_data(bits);
    let palette = palette.iter().map(|state| {
        let block = state.to_block();
        let properties = block.property_values(*state).collect();
        let entry = PaletteEntry::with_properties(format!("minecraft:{}", block.name), properties);
        NbtTag::Compound(entry.to_nbt_compound())
    });
    let mut nbt = NbtCompound::new();
    nbt.put_list("palette", palette.collect());
    if !data.is_empty() {
        nbt.put("data", NbtTag::LongArray(data.into_vec()));
    }
    nbt
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Protocol;
    use puffkin_data::packet::CURRENT_MC_VERSION;
    use puffkin_java_multiversion::ClientBlockStates;
    use puffkin_util::version::JavaMinecraftVersion;
    use std::sync::Arc;

    fn blueprint() -> Blueprint {
        let mut palette = BlockPalette::Homogeneous(Block::VOID_AIR.default_state.id);
        palette.set(1, 2, 3, Block::CHEST.default_state.id);
        palette.set(4, 5, 6, Block::STRUCTURE_VOID.default_state.id);
        let mut chest = NbtCompound::new();
        chest.put_string("CustomName", "Loot".to_string());
        let mut pig = NbtCompound::new();
        pig.put_string("id", "minecraft:pig".to_string());
        pig.put_string("CustomName", "Oink".to_string());
        Blueprint {
            header: Header {
                name: "House".to_string(),
                author: "Someone".to_string(),
                tags: vec!["small".to_string(), "wood".to_string()],
                block_count: 2,
                contains_air: false,
                thumbnail: vec![1, 2, 3],
            },
            sections: std::iter::once((Vector3::new(-1, 0, 2), palette)).collect(),
            block_entities: vec![(
                BlockPos::new(-15, 2, 35),
                CompressedBlockEntity::compress(chest).unwrap(),
            )],
            entities: vec![pig],
        }
    }

    fn client(protocol: Protocol, version: JavaMinecraftVersion) -> ClientBlocks {
        ClientBlocks::new(
            ClientVersion::new(protocol, version, None, true),
            ClientBlockStates::new(version).map(Arc::new),
            Arc::default(),
        )
    }

    fn current() -> ClientBlocks {
        client(Protocol::CURRENT, CURRENT_MC_VERSION)
    }

    fn packet(blueprint: &Blueprint, blocks: &ClientBlocks) -> Vec<u8> {
        let mut data = Vec::new();
        blueprint.write(&mut data, blocks).unwrap();
        data
    }

    /// Data can have its keys in another order after an upgrade.
    fn assert_same(one: &Blueprint, other: &Blueprint) {
        assert_eq!(one.header, other.header);
        assert_eq!(one.entities, other.entities);
        assert_eq!(one.sections.len(), other.sections.len());
        for (position, blocks) in &one.sections {
            assert!(blocks.iter().eq(other.sections[position].iter()));
        }
        let block_entities = |blueprint: &Blueprint| -> Vec<_> {
            let block_entities = blueprint.block_entities.iter();
            block_entities
                .map(|(position, data)| (*position, data.decompress(false).unwrap()))
                .collect()
        };
        assert_eq!(block_entities(one), block_entities(other));
    }

    #[test]
    fn uploads_stay_the_same_in_the_file() {
        let clients = [
            current(),
            client(Protocol::V10, JavaMinecraftVersion::V_1_20),
            client(Protocol::V9, JavaMinecraftVersion::V_1_20_5),
            client(Protocol::V8, JavaMinecraftVersion::V_1_21_4),
            client(Protocol::V7, JavaMinecraftVersion::V_1_20),
        ];
        for blocks in clients {
            let sent = packet(&blueprint(), &blocks);
            let mut reader = sent.as_slice();
            let uploaded = Blueprint::read(&mut reader, &blocks).unwrap();
            assert!(reader.is_empty());
            let file = uploaded.write_file(blocks.client()).unwrap();
            let saved = Blueprint::read_file(&mut file.as_slice()).unwrap();
            let mut expected = blueprint();
            if blocks.protocol() < Protocol::V9 {
                // It means nothing in packets of these clients.
                let nothing = Block::VOID_AIR.default_state.id;
                for section in expected.sections.values_mut() {
                    section.set(4, 5, 6, nothing);
                }
            }
            if blocks.client().blueprints < Layout::Entities {
                expected.entities.clear();
            }
            assert_same(&saved, &expected);
        }
    }

    #[test]
    fn older_clients_get_the_names_of_their_version() {
        let blocks = client(Protocol::V9, JavaMinecraftVersion::V_1_20);
        let sent = packet(&blueprint(), &blocks);
        let sent = Blueprint::read(&mut sent.as_slice(), &blocks).unwrap();
        let chest = sent.block_entities[0].1.decompress(false).unwrap();
        assert_eq!(chest.get_string("CustomName"), Some("\"Loot\""));
        assert_eq!(sent.entities[0].get_string("CustomName"), Some("\"Oink\""));
    }

    /// `minecraft:grass` got another name in 1.20.3.
    #[test]
    fn blocks_of_old_files_are_upgraded() {
        let mut entry = NbtCompound::new();
        entry.put_string("Name", "minecraft:grass".to_string());
        let mut blocks = NbtCompound::new();
        blocks.put_list("palette", vec![NbtTag::Compound(entry)]);
        let mut section = NbtCompound::new();
        section.put_compound("BlockStates", blocks);
        let mut nbt = NbtCompound::new();
        nbt.put_list("BlockRegion", vec![NbtTag::Compound(section)]);
        update_blocks(&mut nbt, 3465);
        let blocks = compounds(&nbt, "BlockRegion").next().unwrap();
        let blocks = read_blocks(blocks.get_compound("BlockStates").unwrap(), VERSION);
        assert_eq!(blocks.get(0, 0, 0), Block::SHORT_GRASS.default_state.id);
    }

    #[test]
    fn incomplete_files_are_refused() {
        let file = blueprint().write_file(current().client()).unwrap();
        for length in 0..file.len() {
            assert!(
                Blueprint::read_file(&mut &file[..length]).is_err(),
                "{length}"
            );
        }
    }

    #[test]
    fn structure_void_is_nothing_in_old_files() {
        let blocks = write_blocks(&blueprint().sections[&Vector3::new(-1, 0, 2)]);
        let state = |version| read_blocks(&blocks, version).get(4, 5, 6);
        assert_eq!(
            state(LAST_STRUCTURE_VOID_VERSION),
            Block::VOID_AIR.default_state.id
        );
        assert_eq!(state(VERSION), Block::STRUCTURE_VOID.default_state.id);
    }
}
