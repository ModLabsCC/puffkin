//! Chunks that clients ask for because they are too far away to have them.

use std::{
    sync::{Arc, PoisonError},
    time::Instant,
};

use puffkin_core::{entity::player::Player, world::World};
use puffkin_protocol::{
    VarInt,
    java::client::play::CCustomPayload,
    ser::{NetworkReadExt, NetworkWriteExt, ReadingError, WritingError},
};
use puffkin_util::math::{position::BlockPos, vector2::Vector2};
use puffkin_world::chunk::ChunkData;
use rustc_hash::FxHashMap;
use tracing::warn;

use crate::{
    Axiom,
    block_entity::compress_for,
    chunk_loads::{ChunkLoads, Next},
    context::Context,
    permission::Permission,
    player::MAX_NAME_LENGTH,
    protocol::Protocol,
    queue::{self, Operation},
    wire::{ClientBlocks, END_OF_POSITIONS, MAX_PAYLOAD_SIZE, read_list},
};

const RESPONSE: &str = "axiom:response_chunk_data";
/// What clients before protocol 7 get instead.
const BLOCK_ENTITY_RESPONSE: &str = "axiom:block_entities";

pub fn request_chunks(context: Context, reader: &mut &[u8]) -> Result<(), ReadingError> {
    let id = reader.get_i64_be()?;
    let name = reader.get_str_bounded(MAX_NAME_LENGTH)?;
    let with_block_entities = reader.get_bool()?;
    let block_entities = read_positions(reader)?;
    let sections = read_positions(reader)?;
    request(
        context,
        id,
        &name,
        block_entities,
        sections,
        with_block_entities,
    );
    Ok(())
}

/// `RequestBlockEntityPacketListener`, which the plugin had for clients before protocol 7.
pub fn request_block_entities(context: Context, reader: &mut &[u8]) -> Result<(), ReadingError> {
    let id = reader.get_i64_be()?;
    let name = reader.get_str_bounded(MAX_NAME_LENGTH)?;
    let block_entities = read_positions(reader)?;
    request(context, id, &name, block_entities, Vec::new(), false);
    Ok(())
}

fn read_positions(reader: &mut &[u8]) -> Result<Vec<i64>, ReadingError> {
    let limit = reader.len() / size_of::<i64>();
    read_list(reader, limit, |reader| reader.get_i64_be())
}

/// Answers with block entities and chunk sections.
fn request(
    context: Context,
    id: i64,
    name: &str,
    mut block_entities: Vec<i64>,
    mut sections: Vec<i64>,
    with_block_entities: bool,
) {
    let world = context.player.world();
    let Some(blocks) = context.blocks() else {
        return;
    };
    let response = Response::new(context.player.clone(), blocks, id);
    if !context.may(Permission::ChunkRequest) || !context.may_modify(&world, name) {
        // The client waits for an answer.
        response.finish();
        return;
    }
    let may_see_block_entities = context.may(Permission::ChunkRequestBlockEntity);
    if !may_see_block_entities {
        block_entities.clear();
    }
    if context.axiom.config.max_chunk_load_distance == 0 {
        // The client has every chunk it may use.
        sections.clear();
    }

    let mut chunks: FxHashMap<Vector2<i32>, Request> = FxHashMap::default();
    for position in block_entities.into_iter().map(BlockPos::from_i64) {
        let request = chunks.entry(position.chunk_position()).or_default();
        request.block_entities.push(position);
    }
    for section in sections
        .into_iter()
        .map(|section| BlockPos::from_i64(section).0)
    {
        let chunk = Vector2::new(section.x, section.z);
        chunks.entry(chunk).or_default().sections.push(section.y);
    }
    let operation = ReadChunks {
        loads: ChunkLoads::new(chunks.keys().copied().collect()),
        unfinished: None,
        chunks,
        with_block_entities: with_block_entities && may_see_block_entities,
        response: Some(response),
    };
    queue::add(context.axiom, &world, Box::new(operation));
}

/// What a client wants to know about one chunk.
#[derive(Default)]
struct Request {
    sections: Vec<i32>,
    block_entities: Vec<BlockPos>,
}

/// `RequestChunksOperation`.
struct ReadChunks {
    chunks: FxHashMap<Vector2<i32>, Request>,
    loads: ChunkLoads,
    /// Has block entities left that didn't fit into the last tick, and is still held.
    unfinished: Option<Vector2<i32>>,
    /// Whether to add the block entities of the sections.
    with_block_entities: bool,
    /// `None` once it is sent.
    response: Option<Response>,
}

impl Operation for ReadChunks {
    fn run(&mut self, axiom: &Axiom, world: &Arc<World>, deadline: Instant) -> bool {
        let Some(response) = &mut self.response else {
            return true;
        };
        loop {
            if response.player.client.closed() {
                if let Some(chunk) = self.unfinished.take() {
                    world.release_chunk(chunk);
                }
                self.loads.cancel(world);
                return true;
            }
            let center = response.player.position().to_block_pos().chunk_position();
            let distance = axiom.config.max_chunk_load_distance;
            let next = match self.unfinished.take() {
                Some(chunk) => Next::Chunk(chunk),
                None => self.loads.next(world, center, distance),
            };
            match next {
                Next::Chunk(position) => {
                    let request = self.chunks.remove(&position).unwrap_or_default();
                    let chunk = world.level.read_chunk_sync(&position, Arc::clone);
                    let rest = chunk.and_then(|chunk| {
                        response
                            .add_chunk(world, &chunk, request, self.with_block_entities, deadline)
                            .unwrap_or_else(|error| {
                                warn!("Failed to write a chunk for Axiom: {error}");
                                None
                            })
                    });
                    if let Some(rest) = rest {
                        self.chunks.insert(position, rest);
                        self.unfinished = Some(position);
                    } else {
                        world.release_chunk(position);
                    }
                }
                Next::Later => return false,
                Next::Done => break,
            }
            if Instant::now() >= deadline {
                return false;
            }
        }
        if let Some(response) = self.response.take() {
            response.finish();
        }
        true
    }
}

/// An answer that is sent in several parts if it is too large.
struct Response {
    player: Arc<Player>,
    blocks: ClientBlocks,
    id: i64,
    /// How many are in `block_entities`.
    block_entity_count: i32,
    block_entities: Vec<u8>,
    sections: Vec<u8>,
}

impl Response {
    const fn new(player: Arc<Player>, blocks: ClientBlocks, id: i64) -> Self {
        Self {
            player,
            blocks,
            id,
            block_entity_count: 0,
            block_entities: Vec::new(),
            sections: Vec::new(),
        }
    }

    /// Returns what is left at the deadline.
    fn add_chunk(
        &mut self,
        world: &World,
        chunk: &ChunkData,
        mut request: Request,
        with_block_entities: bool,
        deadline: Instant,
    ) -> Result<Option<Request>, WritingError> {
        request.sections.sort_unstable();
        request.sections.dedup();
        let mut has_blocks = false;
        for y in &request.sections {
            if let Some(section) = write_section(chunk, *y, &self.blocks)? {
                has_blocks |= section.has_blocks;
                if self.make_room(section.data.len()) {
                    self.sections.extend_from_slice(&section.data);
                }
            }
        }
        if with_block_entities && has_blocks {
            let mut positions: Vec<BlockPos> = chunk
                .pending_block_entities
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .keys()
                .copied()
                .collect();
            if let Some(live) = world.block_entities.get(&Vector2::new(chunk.x, chunk.z)) {
                positions.extend(live.keys());
            }
            positions.retain(|position| request.sections.contains(&(position.0.y >> 4)));
            request.block_entities.extend(positions);
        }
        request
            .block_entities
            .sort_unstable_by_key(BlockPos::as_long);
        request.block_entities.dedup();
        let mut block_entities = request.block_entities.into_iter();
        for position in block_entities.by_ref() {
            let Some(block_entity) = world
                .get_block_entity_nbt_in_chunk(chunk, &position)
                .and_then(|nbt| compress_for(self.blocks.client(), nbt))
            else {
                continue;
            };
            let mut data = Vec::new();
            data.write_i64_be(position.as_long())?;
            block_entity.write(&mut data)?;
            if self.make_room(data.len()) {
                self.block_entities.extend_from_slice(&data);
                self.block_entity_count += 1;
            }
            // Translating a full chest for an older client can take a millisecond.
            if Instant::now() >= deadline {
                break;
            }
        }
        let block_entities: Vec<_> = block_entities.collect();
        Ok((!block_entities.is_empty()).then(|| Request {
            sections: Vec::new(),
            block_entities,
        }))
    }

    /// Whether there is only one answer, without chunk sections.
    fn is_single(&self) -> bool {
        self.blocks.protocol() < Protocol::V7
    }

    /// Sends what is there if the next bytes don't fit anymore. Returns false if they can't be
    /// sent at all.
    fn make_room(&mut self, size: usize) -> bool {
        if self.block_entities.len() + self.sections.len() + size > MAX_PAYLOAD_SIZE {
            if self.is_single() {
                return false;
            }
            self.send(false);
            self.block_entity_count = 0;
            self.block_entities.clear();
            self.sections.clear();
        }
        true
    }

    fn finish(self) {
        self.send(true);
    }

    fn send(&self, finished: bool) {
        let channel = if self.is_single() {
            BLOCK_ENTITY_RESPONSE
        } else {
            RESPONSE
        };
        match self.write(finished) {
            Ok(data) => self
                .player
                .try_send_client_packet(&CCustomPayload::new(channel, &data)),
            Err(error) => warn!("Failed to write chunks for Axiom: {error}"),
        }
    }

    fn write(&self, finished: bool) -> Result<Vec<u8>, WritingError> {
        let mut data = Vec::new();
        data.write_i64_be(self.id)?;
        if self.is_single() {
            data.write_var_int(&VarInt(self.block_entity_count))?;
            data.write_slice(&self.block_entities)?;
            return Ok(data);
        }
        for entries in [&self.block_entities, &self.sections] {
            data.write_slice(entries)?;
            data.write_i64_be(END_OF_POSITIONS)?;
        }
        data.write_bool(finished)?;
        Ok(data)
    }
}

struct SectionData {
    has_blocks: bool,
    data: Vec<u8>,
}

/// `None` for sections outside of the world.
fn write_section(
    chunk: &ChunkData,
    y: i32,
    blocks: &ClientBlocks,
) -> Result<Option<SectionData>, WritingError> {
    let index = usize::try_from(y - (chunk.section.min_y >> 4));
    chunk.section.with_blocks(|sections| {
        let Some(section) = index.ok().and_then(|index| sections.get(index)) else {
            return Ok(None);
        };
        let mut data = Vec::new();
        data.write_i64_be(BlockPos::new(chunk.x, y, chunk.z).as_long())?;
        let has_blocks = section.non_air_block_count() > 0;
        data.write_bool(has_blocks)?;
        if has_blocks {
            blocks.write_section(&mut data, section)?;
        }
        Ok(Some(SectionData { has_blocks, data }))
    })
}
