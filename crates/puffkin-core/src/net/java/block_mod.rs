//! Real blocks for Java players who have the Fabric mod in `client-mod`, see
//! [`puffkin_data::custom_block`].
//!
//! The server asks for the mod in the configuration phase, and tells it which blocks packs added.
//! Chunks and block updates stay the same for all clients: they have [`BlockStateId::for_java`] in
//! them. Where others get a display, the mod hears which block it really is, and puts it there.
//! Whenever the server sends the other block again, the mod keeps its own.
//!
//! The mod has no ids for blocks that it doesn't know, so the messages count the added states.

use std::sync::{Mutex, PoisonError};

use bytes::Bytes;
use puffkin_data::{
    Block, BlockId, BlockStateId, block_properties::SOUND_TYPES, custom_block,
    data_component::DataComponent, data_component_impl::ItemModelImpl, item::Item, loaded_tags,
    packet::CURRENT_MC_VERSION, tag::RegistryKey, world::WorldEvent,
};
use puffkin_protocol::{
    VarInt,
    java::{
        client::{config::CPluginMessage, play::CCustomPayload},
        server::config::SPluginMessage,
    },
    ser::{NetworkReadExt, NetworkWriteExt, WritingError},
};
use puffkin_util::math::position::BlockPos;
use puffkin_world::chunk::{ChunkData, palette::BlockPalette};

use super::{JavaClient, pending::PendingConnection};
use crate::world::block_displays::quarter_turns;

const CHANNEL: &str = "puffkin:blocks";
/// Counts up when an older mod can't read the messages any more. Then its players get displays.
const PROTOCOL: i32 = 1;

/// The first byte of a message.
#[repr(u8)]
enum Message {
    /// Asks for the protocol of the mod. The mod doesn't say it by itself, because a proxy may have
    /// no server yet that it could tell.
    Hello,
    /// All added blocks.
    Blocks,
    /// Where they are in a chunk.
    Chunk,
    /// Which one is at some positions now.
    Changes,
    /// A world event about one of them.
    Event,
}

/// The first id that the mod of a client has not heard of.
#[derive(Default)]
pub(super) struct Described(Mutex<u16>);

impl Message {
    fn write(
        self,
        write: impl FnOnce(&mut Vec<u8>) -> Result<(), WritingError>,
    ) -> Option<Vec<u8>> {
        let mut data = vec![self as u8];
        write(&mut data).ok()?;
        Some(data)
    }

    fn packet(self, write: impl FnOnce(&mut Vec<u8>) -> Result<(), WritingError>) -> Option<Bytes> {
        let data = self.write(write)?;
        JavaClient::encode_packet(&CCustomPayload::new(CHANNEL, &data)).ok()
    }
}

fn write_count(data: &mut Vec<u8>, count: usize) -> Result<(), WritingError> {
    data.write_var_int(&VarInt(count as i32))
}

/// The number of an added state in the messages.
fn number(state: BlockStateId) -> Option<VarInt> {
    let is_added = state.is_custom() && !state.to_block().is_missing();
    is_added.then(|| VarInt((state.as_u16() - BlockStateId::COUNT).into()))
}

/// All added blocks. Everything that a block has from its base is empty, and -1 if it is a number.
fn blocks() -> Option<Vec<u8>> {
    let blocks = custom_block::all();
    // The mod knows that a block has the tags of its base.
    let tags = loaded_tags::snapshot();
    let tags = tags.all(RegistryKey::Block);
    let added_to: Vec<_> = (tags.iter())
        .filter(|(_, ids)| ids.iter().any(|id| *id >= BlockId::COUNT))
        .collect();
    Message::Blocks.write(|data| {
        write_count(data, blocks.len())?;
        for block in blocks {
            let Some(custom) = block.custom else {
                continue;
            };
            let definition = custom.definition();
            data.write_string(block.name)?;
            data.write_string(&custom.base.full_name())?;
            data.write_f32(block.hardness)?;
            data.write_f32(block.blast_resistance)?;
            data.write_i8(definition.light.map_or(-1, |light| light as i8))?;
            data.write_i8(definition.requires_tool.map_or(-1, i8::from))?;
            let sound = definition
                .sound
                .map(|index| SOUND_TYPES[usize::from(index)].name);
            data.write_string(sound.unwrap_or_default())?;
            data.write_i8(definition.map_color.map_or(-1, |color| color as i8))?;
            data.write_string(&model_of(block))?;
            let id = block.id.as_u16();
            let tags: Vec<_> = (added_to.iter())
                .filter(|(_, ids)| ids.contains(&id))
                .map(|(name, _)| *name)
                .collect();
            write_count(data, tags.len())?;
            for tag in tags {
                data.write_string(tag)?;
            }
            let first = block.states[0].id.as_u16() - BlockStateId::COUNT;
            write_count(data, first.into())?;
            write_count(data, block.states.len())?;
            for state in block.states {
                data.write_var_int(&VarInt(state.id.for_java().as_u16().into()))?;
                data.write_u8(turns(state.id))?;
            }
        }
        Ok(())
    })
}

/// The item model of a block with a display. Any other looks like the block that clients get.
fn model_of(block: &Block) -> String {
    let has_display = block.custom.is_some_and(|custom| custom.has_display);
    let item = Item::from_id(block.item_id).filter(|_| has_display);
    let components = item.map(|item| item.components).into_iter().flatten();
    (components.filter(|(id, _)| *id == DataComponent::ItemModel))
        .find_map(|(_, model)| model.as_any().downcast_ref::<ItemModelImpl>())
        .map(|model| model.id.to_string())
        .unwrap_or_default()
}

/// How the model of a state turns, in the quarters of `x` and `y` in the block states of a
/// resource pack. Those go the other way.
fn turns(state: BlockStateId) -> u8 {
    let [x, y] = quarter_turns(state).map(|turns| turns.wrapping_neg() as u8 & 3);
    x | y << 2
}

/// Where the added blocks of a chunk are: for each section that has some, how many blocks follow
/// that are none, how many that are the same, and which one.
pub fn chunk(chunk: &ChunkData) -> Option<Bytes> {
    const SIZE: usize = BlockPalette::SIZE;
    let mut count = 0;
    let mut sections = Vec::new();
    chunk.section.with_blocks(|blocks| {
        for (index, section) in blocks.iter().enumerate() {
            if !section.contains_matching(|state| number(state).is_some()) {
                continue;
            }
            let (mut gap, mut runs) = (0, Vec::<(usize, usize, BlockStateId)>::new());
            for at in 0..SIZE.pow(3) {
                let state = section.get(at % SIZE, at / SIZE.pow(2), at / SIZE % SIZE);
                match runs.last_mut() {
                    Some((_, length, last)) if gap == 0 && *last == state => *length += 1,
                    _ if number(state).is_some() => {
                        runs.push((gap, 1, state));
                        gap = 0;
                    }
                    _ => gap += 1,
                }
            }
            count += 1;
            sections.push((index, runs));
        }
    });
    if count == 0 {
        return None;
    }
    Message::Chunk.packet(|data| {
        data.write_i32(chunk.x)?;
        data.write_i32(chunk.z)?;
        write_count(data, count)?;
        for (index, runs) in sections {
            write_count(data, index)?;
            write_count(data, runs.len())?;
            for (gap, length, state) in runs {
                write_count(data, gap)?;
                write_count(data, length)?;
                data.write_var_int(&number(state).unwrap_or_default())?;
            }
        }
        Ok(())
    })
}

/// The blocks that are at some positions now. 0 is for one that clients know.
pub fn changes(
    blocks: impl ExactSizeIterator<Item = (BlockPos, Option<BlockStateId>)>,
) -> Option<Bytes> {
    Message::Changes.packet(|data| {
        write_count(data, blocks.len())?;
        for (position, state) in blocks {
            data.write_i64(position.as_long())?;
            let number = state.and_then(number).map_or(0, |number| number.0 + 1);
            data.write_var_int(&VarInt(number))?;
        }
        Ok(())
    })
}

/// A world event whose data is an added state.
pub fn event(event: WorldEvent, position: BlockPos, state: BlockStateId) -> Option<Bytes> {
    let number = number(state)?;
    Message::Event.packet(|data| {
        data.write_i32(event as i32)?;
        data.write_i64(position.as_long())?;
        data.write_var_int(&number)
    })
}

impl PendingConnection {
    /// Asks whether the client has the mod.
    pub(super) async fn look_for_block_mod(&mut self) {
        if custom_block::exist() && self.version.load() == CURRENT_MC_VERSION {
            let hello = [Message::Hello as u8];
            self.send_packet_now(&CPluginMessage::new(CHANNEL, &hello))
                .await;
        }
    }

    /// Remembers the mod of the client, and tells it about the added blocks. They have to be there
    /// before the client loads the resource packs. Returns whether the message was from the mod.
    pub(super) async fn meet_block_mod(&mut self, message: &SPluginMessage<'_>) -> bool {
        if message.channel != CHANNEL {
            return false;
        }
        let mut data = message.data;
        let is_known = data
            .get_var_int()
            .is_ok_and(|version| version.0 == PROTOCOL);
        if !is_known || self.version.load() != CURRENT_MC_VERSION || self.finish_config_sent {
            return true;
        }
        let end = custom_block::end_of_ids().1;
        self.block_mod = Some(Described(end.into()));
        if let Some(blocks) = blocks() {
            self.send_packet_now(&CPluginMessage::new(CHANNEL, &blocks))
                .await;
        }
        true
    }
}

impl JavaClient {
    /// Whether the client can show added blocks by itself.
    pub(crate) const fn has_block_mod(&self) -> bool {
        self.block_mod.is_some()
    }

    /// Tells the mod about blocks that it has not heard of. It has to know a block before it gets
    /// one.
    pub(crate) fn describe_blocks(&self, send: &mut dyn FnMut(Bytes)) {
        let Some(Described(known)) = &self.block_mod else {
            return;
        };
        let mut known = known.lock().unwrap_or_else(PoisonError::into_inner);
        let end = custom_block::end_of_ids().1;
        if *known == end {
            return;
        }
        *known = end;
        if let Some(blocks) = blocks()
            && let Ok(packet) = Self::encode_packet(&CCustomPayload::new(CHANNEL, &blocks))
        {
            send(packet);
        }
    }

    /// Before the client gets new tags, because packs can also add a block to one.
    pub(crate) fn describe_blocks_again(&self) {
        if let Some(Described(known)) = &self.block_mod {
            *known.lock().unwrap_or_else(PoisonError::into_inner) = BlockStateId::COUNT;
            self.describe_blocks(&mut |packet| self.try_enqueue_packet(packet));
        }
    }

    /// Sends a message of this module.
    pub(crate) fn send_to_block_mod(&self, message: Bytes) {
        self.describe_blocks(&mut |packet| self.try_enqueue_packet(packet));
        self.try_enqueue_packet(message);
    }
}

#[cfg(test)]
mod tests {
    use puffkin_data::custom_block::Definition;

    use super::*;

    fn added(name: &str, definition: Definition) -> &'static Block {
        custom_block::add(&format!("mod:{name}"), &Item::DIAMOND, definition).unwrap()
    }

    fn var_int(data: &mut Vec<u8>, value: impl Into<i32>) {
        data.write_var_int(&VarInt(value.into())).unwrap();
    }

    fn string(data: &mut Vec<u8>, text: &str) {
        var_int(data, text.len() as i32);
        data.extend(text.as_bytes());
    }

    #[test]
    fn a_block_has_what_differs_from_its_base() {
        let furnace = Definition {
            hardness: Some(2.0),
            light: Some(7),
            requires_tool: Some(false),
            sound: custom_block::sound_type("minecraft:metal"),
            ..Definition::of(&Block::FURNACE)
        };
        let furnace = added("furnace", furnace);
        let mut expected = Vec::new();
        string(&mut expected, "mod:furnace");
        string(&mut expected, "minecraft:furnace");
        expected.extend(2.0f32.to_be_bytes());
        expected.extend(3.5f32.to_be_bytes());
        expected.extend([7, 0]);
        string(&mut expected, "minecraft:metal");
        expected.push(0xFF);
        string(&mut expected, "minecraft:diamond");
        expected.push(0);
        let first = furnace.states[0].id.as_u16() - BlockStateId::COUNT;
        var_int(&mut expected, first);
        // North, south, west and east, each of them lit and not. In the block states of the game
        // these are turned by y = 0, 180, 270 and 90.
        expected.push(8);
        for turns in [0, 0, 2, 2, 3, 3, 1, 1] {
            var_int(&mut expected, Block::BARRIER.default_state.id.as_u16());
            expected.push(turns << 2);
        }
        let sent = blocks().unwrap();
        assert_eq!(sent[0], 1);
        let has_it = sent.windows(expected.len()).any(|part| part == expected);
        assert!(has_it, "{expected:?} is not in {sent:?}");
    }

    #[test]
    fn a_chunk_has_its_added_blocks_in_runs() {
        let lamp = added("lamp", Definition::of(&Block::REDSTONE_LAMP));
        let [lit, unlit] = [0, 1].map(|index| lamp.states[index].id);
        let data = ChunkData::empty(3, -2);
        assert!(chunk(&data).is_none());
        let bottom = data.section.min_y + 16;
        for (x, y, z, state) in [
            (4, 0, 0, Block::STONE.default_state.id),
            (5, 0, 0, lit),
            (6, 0, 0, lit),
            (7, 0, 0, unlit),
            (2, 1, 3, lit),
        ] {
            data.set_block_absolute_y(x, bottom + y, z, state);
        }
        let mut expected = vec![2, 0, 0, 0, 3, 0xFF, 0xFF, 0xFF, 0xFE];
        expected.extend([1, 1, 3]);
        for (gap, length, state) in [(5, 2, lit), (0, 1, unlit), (256 + 3 * 16 + 2 - 8, 1, lit)] {
            var_int(&mut expected, gap);
            var_int(&mut expected, length);
            var_int(&mut expected, state.as_u16() - BlockStateId::COUNT);
        }
        let sent = chunk(&data).unwrap();
        assert!(sent.ends_with(&expected), "{expected:?} is not in {sent:?}");
    }
}
