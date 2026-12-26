//! Formats that several packets share.

use std::{collections::HashSet, sync::Arc};

use puffkin_core::net::java::chunk_data::level_chunk::write_palette;
use puffkin_data::{Block, BlockStateId};
use puffkin_java_multiversion::ClientBlockStates;
use puffkin_protocol::{
    VarInt,
    ser::{NetworkReadExt, NetworkWriteExt, ReadingError, WritingError},
};
use puffkin_util::{encompassing_bits, version::JavaMinecraftVersion};
use puffkin_world::chunk::palette::BlockPalette;
use rustc_hash::FxBuildHasher;

use crate::protocol::{ClientVersion, Protocol};

/// Ends a list of packed positions. No world has this one.
pub const END_OF_POSITIONS: i64 = 0x8000_0020_0000_0800u64.cast_signed();

/// Clients don't accept larger payloads. Some bytes stay free for what is around the entries.
pub const MAX_PAYLOAD_SIZE: usize = 0x10_0000 - 64;

/// Blocks in a chunk section.
pub const SECTION_VOLUME: usize = 16 * 16 * 16;

/// The most bits of a block palette with a list, and the least bits it is packed with.
const MAX_LIST_BITS: u8 = 8;
const MIN_LIST_BITS: u8 = 4;

/// Reads a list whose length the client chose.
pub fn read_list<T>(
    reader: &mut &[u8],
    limit: usize,
    read: impl Fn(&mut &[u8]) -> Result<T, ReadingError>,
) -> Result<Vec<T>, ReadingError> {
    let length = read_length(reader, limit)?;
    // Every entry has at least one byte.
    let mut list = Vec::with_capacity(length.min(reader.len()));
    for _ in 0..length {
        list.push(read(reader)?);
    }
    Ok(list)
}

pub fn read_length(reader: &mut &[u8], limit: usize) -> Result<usize, ReadingError> {
    let length = reader.get_var_int()?.0;
    usize::try_from(length)
        .ok()
        .filter(|length| *length <= limit)
        .ok_or_else(|| ReadingError::TooLarge(format!("{length} entries, limit is {limit}")))
}

/// Writes a byte array with its length.
pub fn write_bytes(data: &mut Vec<u8>, bytes: &[u8]) -> Result<(), WritingError> {
    data.write_var_int(&VarInt(bytes.len() as i32))?;
    data.write_slice(bytes)
}

/// Reads packed positions up to [`END_OF_POSITIONS`], each followed by what `read` takes.
pub fn read_until_end<T>(
    reader: &mut &[u8],
    mut read: impl FnMut(&mut &[u8], i64) -> Result<T, ReadingError>,
) -> Result<Vec<T>, ReadingError> {
    let mut entries = Vec::new();
    loop {
        let position = reader.get_i64_be()?;
        if position == END_OF_POSITIONS {
            return Ok(entries);
        }
        entries.push(read(reader, position)?);
    }
}

pub type BlockSet = HashSet<BlockStateId, FxBuildHasher>;

/// Turns the block ids of one client into blocks it may place.
#[derive(Clone)]
pub struct ClientBlocks {
    client: ClientVersion,
    /// The ids of an older client. `None` if it uses the server's.
    older: Option<Arc<ClientBlockStates>>,
    disallowed: Arc<BlockSet>,
}

impl ClientBlocks {
    pub fn new(
        client: ClientVersion,
        older: Option<Arc<ClientBlockStates>>,
        disallowed: Arc<BlockSet>,
    ) -> Self {
        Self {
            client,
            older: older.filter(|states| !states.is_current()),
            disallowed,
        }
    }

    /// The same for a player who may place every block.
    pub fn with_every_block(self) -> Self {
        Self {
            disallowed: Arc::default(),
            ..self
        }
    }

    pub const fn client(&self) -> ClientVersion {
        self.client
    }

    /// The version of Axiom's protocol.
    pub const fn protocol(&self) -> Protocol {
        self.client.protocol
    }

    /// The Minecraft version.
    pub const fn version(&self) -> JavaMinecraftVersion {
        self.client.minecraft
    }

    /// The block behind an id. `None` leaves the current block alone: Axiom has a block that means
    /// that, and blocks that don't exist here or aren't allowed are left out the same way.
    pub fn state(&self, id: i32) -> Result<Option<BlockStateId>, ReadingError> {
        let state = match &self.older {
            Some(states) => states.get(id as u32),
            None => Some(
                u16::try_from(id)
                    .ok()
                    .and_then(BlockStateId::new)
                    .ok_or_else(|| ReadingError::Message(format!("unknown block state {id}")))?,
            ),
        };
        Ok(state.filter(|state| {
            *state != self.protocol().empty_block() && !self.disallowed.contains(state)
        }))
    }

    /// Writes the blocks of a chunk section with the client's ids.
    pub fn write_section(
        &self,
        data: &mut Vec<u8>,
        section: &BlockPalette,
    ) -> Result<(), WritingError> {
        let Some(states) = &self.older else {
            return write_palette(data, section.convert_network());
        };
        let mut current = Vec::new();
        write_palette(&mut current, section.convert_network())?;
        let section = states
            .section_from_current(&current)
            .ok_or_else(|| WritingError::Message("no blocks for this version".to_string()))?;
        data.write_slice(&section)
    }

    /// The same, with void air for blocks that are left alone.
    pub fn write_section_with_gaps(
        &self,
        data: &mut Vec<u8>,
        section: &BlockPalette,
    ) -> Result<(), WritingError> {
        let void_air = Block::VOID_AIR.default_state.id;
        let empty = self.protocol().empty_block();
        if empty == void_air {
            return self.write_section(data, section);
        }
        let mut translated = BlockPalette::Homogeneous(empty);
        for (index, state) in section.iter().enumerate() {
            if state != void_air {
                translated.set(index & 15, index >> 8, index >> 4 & 15, state);
            }
        }
        self.write_section(data, &translated)
    }

    fn direct_bits(&self) -> u8 {
        self.older.as_ref().map_or_else(
            || encompassing_bits(usize::from(BlockStateId::COUNT)),
            |states| states.direct_bits,
        )
    }
}

/// The blocks of one chunk section, indexed by `y << 8 | z << 4 | x`. `None` leaves a block
/// alone.
pub enum SectionBlocks {
    Single(Option<BlockStateId>),
    Mixed(Box<[Option<BlockStateId>]>),
}

impl SectionBlocks {
    /// Vanilla `PalettedContainer.read`.
    pub fn read(reader: &mut &[u8], blocks: &ClientBlocks) -> Result<Self, ReadingError> {
        let bits = reader.get_u8()?;
        if bits == 0 {
            let state = blocks.state(reader.get_var_int()?.0)?;
            // Before 1.21.5, the empty list of longs has a length too.
            if blocks.version() < JavaMinecraftVersion::V_1_21_5 {
                read_length(reader, 0)?;
            }
            return Ok(Self::Single(state));
        }
        let (bits, palette) = if bits <= MAX_LIST_BITS {
            let palette = read_list(reader, 1 << bits, |reader| {
                blocks.state(reader.get_var_int()?.0)
            })?;
            (bits.max(MIN_LIST_BITS), Some(palette))
        } else {
            (blocks.direct_bits(), None)
        };

        let per_long = 64 / usize::from(bits);
        let longs = SECTION_VOLUME.div_ceil(per_long);
        if blocks.version() < JavaMinecraftVersion::V_1_21_5 {
            let length = read_length(reader, longs)?;
            if length != longs {
                return Err(ReadingError::Message(format!(
                    "{length} longs of blocks instead of {longs}"
                )));
            }
        }
        let mask = (1u64 << bits) - 1;
        let mut states = Vec::with_capacity(SECTION_VOLUME);
        for _ in 0..longs {
            let mut packed = reader.get_u64_be()?;
            for _ in 0..per_long.min(SECTION_VOLUME - states.len()) {
                let value = (packed & mask) as usize;
                packed >>= bits;
                states.push(match &palette {
                    // Vanilla has no entry for it either and gives up on the packet.
                    Some(palette) => *palette.get(value).ok_or_else(|| {
                        ReadingError::Message(format!("missing palette entry {value}"))
                    })?,
                    None => blocks.state(value as i32)?,
                });
            }
        }
        Ok(Self::Mixed(states.into_boxed_slice()))
    }

    pub fn get(&self, index: usize) -> Option<BlockStateId> {
        match self {
            Self::Single(state) => *state,
            Self::Mixed(states) => states.get(index).copied().flatten(),
        }
    }

    /// The blocks to write with their index.
    pub fn iter(&self) -> impl Iterator<Item = (usize, BlockStateId)> + '_ {
        let volume = match self {
            Self::Single(None) => 0,
            _ => SECTION_VOLUME,
        };
        (0..volume).filter_map(|index| Some((index, self.get(index)?)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use puffkin_data::packet::CURRENT_MC_VERSION;
    use puffkin_util::math::position::BlockPos;

    fn current() -> ClientBlocks {
        ClientBlocks::new(client(CURRENT_MC_VERSION), None, Arc::default())
    }

    fn client(version: JavaMinecraftVersion) -> ClientVersion {
        ClientVersion::new(Protocol::CURRENT, version, None, true)
    }

    #[test]
    fn the_end_marker_is_the_position_below_every_world() {
        assert_eq!(
            END_OF_POSITIONS,
            BlockPos::new(-33_554_432, -2048, -33_554_432).as_long()
        );
    }

    /// 1, 16, 200 and 1000 different blocks use every kind of palette. 1.21.4 is the last
    /// version that sends how many longs follow.
    #[test]
    fn sections_read_what_the_server_writes() {
        let older = |version| {
            let states = ClientBlockStates::new(version).map(Arc::new);
            ClientBlocks::new(client(version), states, Arc::default())
        };
        let clients = [
            current(),
            older(JavaMinecraftVersion::V_26_3),
            older(JavaMinecraftVersion::V_1_21_4),
        ];
        assert!(clients[0].older.is_none());
        assert!(clients[1].older.is_some() && clients[2].older.is_some());
        let cases = [1usize, 2, 16, 200, 1000].map(|count| clients.iter().map(move |c| (count, c)));
        for (count, client) in cases.into_iter().flatten() {
            let mut palette = BlockPalette::default();
            let state = |index: usize| Block::REDSTONE_WIRE.states[index % count].id;
            for index in 0..SECTION_VOLUME {
                palette.set(index & 15, index >> 8, index >> 4 & 15, state(index));
            }
            let mut data = Vec::new();
            client.write_section(&mut data, &palette).unwrap();
            let mut reader = data.as_slice();
            let section = SectionBlocks::read(&mut reader, client).unwrap();
            assert!(reader.is_empty(), "{count}: {} bytes left", reader.len());
            assert_eq!(section.iter().count(), SECTION_VOLUME);
            for (index, block) in section.iter() {
                assert_eq!(block, state(index), "{count} at {index}");
            }
        }
    }

    #[test]
    fn empty_and_disallowed_blocks_change_nothing() {
        let stone = Block::STONE.default_state.id;
        let dirt = Block::DIRT.default_state.id;
        let client = |protocol| {
            let client = ClientVersion::new(protocol, CURRENT_MC_VERSION, None, true);
            let disallowed = std::iter::once(dirt).collect();
            ClientBlocks::new(client, None, Arc::new(disallowed))
        };
        let blocks = client(Protocol::V9);
        let id = |state: BlockStateId| i32::from(state.as_u16());
        assert_eq!(blocks.state(id(stone)).unwrap(), Some(stone));
        assert_eq!(blocks.state(id(dirt)).unwrap(), None);
        let void_air = Block::VOID_AIR.default_state.id;
        let structure_void = Block::STRUCTURE_VOID.default_state.id;
        assert_eq!(blocks.state(id(void_air)).unwrap(), None);
        assert_eq!(
            blocks.state(id(structure_void)).unwrap(),
            Some(structure_void)
        );
        let older = client(Protocol::V8);
        assert_eq!(older.state(id(structure_void)).unwrap(), None);
        assert!(blocks.state(-1).is_err());
        assert!(blocks.state(i32::from(BlockStateId::COUNT)).is_err());
    }

    #[test]
    fn broken_sections_are_refused() {
        // Four bits per block with two palette entries, but the blocks use entry 15.
        let mut data = vec![4, 2, 1, 2];
        for _ in 0..256 {
            data.write_i64_be(-1).unwrap();
        }
        assert!(SectionBlocks::read(&mut data.as_slice(), &current()).is_err());
        assert!(SectionBlocks::read(&mut &data[..20], &current()).is_err());
        assert!(SectionBlocks::read(&mut [4, 17].as_slice(), &current()).is_err());
    }

    #[test]
    fn long_lists_are_refused_before_they_are_allocated() {
        let byte = |reader: &mut &[u8]| reader.get_u8();
        let mut data = Vec::new();
        data.write_var_int(&1025.into()).unwrap();
        assert!(read_list(&mut data.as_slice(), 1024, byte).is_err());
        // -1
        let negative = [0xFF, 0xFF, 0xFF, 0xFF, 0x0F];
        assert!(read_list(&mut negative.as_slice(), 1024, byte).is_err());
    }
}
