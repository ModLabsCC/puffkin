//! Changes of whole chunk sections, which most tools send.

use std::{sync::Arc, time::Instant};

use puffkin_core::{
    block::{entities::create_block_entity_for_state, placement::is_game_master_block},
    entity::player::Player,
    world::{World, bulk_edit::ChunkEdit},
};
use puffkin_data::biome::Biome;
use puffkin_datafix::DataFixType;
use puffkin_protocol::ser::{NetworkReadExt, NetworkReadSliceExt, ReadingError};
use puffkin_util::{
    PermissionLvl,
    math::{position::BlockPos, vector2::Vector2, vector3::Vector3},
    version::JavaMinecraftVersion,
};
use rustc_hash::FxHashMap;
use tracing::info;

use crate::{
    Axiom,
    block_entity::{CompressedBlockEntity, block_entity_id},
    chunk_loads::{ChunkLoads, Next},
    context::{Context, warn_player},
    permission::Permission,
    player::MAX_NAME_LENGTH,
    protocol::{ClientVersion, Protocol},
    queue::{self, Operation, chunk_changed},
    wire::{ClientBlocks, SECTION_VOLUME, SectionBlocks, read_until_end},
};

const TYPE_BLOCKS: u8 = 0;
const TYPE_BIOMES: u8 = 1;

/// Older clients send one biome for 4x4x4 blocks.
const OLD_BIOME_SIZE: i32 = 4;

/// One chunk section with the block entities by their index, see [`SectionBlocks`].
struct Section {
    position: Vector3<i32>,
    blocks: SectionBlocks,
    block_entities: Vec<(usize, CompressedBlockEntity)>,
}

pub fn set_buffer(context: Context, reader: &mut &[u8]) -> Result<(), ReadingError> {
    let Some(blocks) = context.blocks() else {
        return Ok(());
    };
    let name = reader.get_str_bounded(MAX_NAME_LENGTH)?;
    reader.get_uuid()?; // Which edit this belongs to
    let is_first_part = blocks.protocol() < Protocol::V9 && !reader.get_bool()?;
    if is_first_part {
        reader.get_compound_nbt(&blocks.version())?; // Where the blocks come from
    }
    let kind = reader.get_u8()?;
    let world = context.player.world();
    let (operation, sections): (Box<dyn Operation>, usize) = match kind {
        TYPE_BLOCKS => {
            let sections = read_until_end(reader, |reader, position| {
                read_section(reader, position, &blocks)
            })?;
            let count = sections.len();
            let operation = SetBlocks::new(
                context.player.clone(),
                blocks.client(),
                sections,
                context.may(Permission::BuildNbt),
            );
            (Box::new(operation), count)
        }
        TYPE_BIOMES => {
            let operation = SetBiomes::read(reader, blocks.version())?;
            let count = operation.sections.len();
            (Box::new(operation), count)
        }
        _ => {
            return Err(ReadingError::Message(format!("unknown buffer type {kind}")));
        }
    };
    let client_available = if blocks.protocol() >= Protocol::V9 {
        Some(reader.get_var_int()?.0)
    } else {
        None
    };

    if context.axiom.config.log_large_changes {
        info!(
            "{} modified {sections} chunk sections ({}) with Axiom",
            context.player.gameprofile.name,
            if kind == TYPE_BLOCKS {
                "blocks"
            } else {
                "biomes"
            },
        );
    }
    if context.use_sections(sections, client_available)
        && context.may(Permission::BuildSection)
        && context.may_modify(&world, &name)
    {
        queue::add(context.axiom, &world, operation);
    }
    Ok(())
}

fn read_section(
    reader: &mut &[u8],
    position: i64,
    blocks: &ClientBlocks,
) -> Result<Section, ReadingError> {
    let blocks = SectionBlocks::read(reader, blocks)?;
    let count = reader.get_var_int()?.0.min(SECTION_VOLUME as i32);
    let block_entities = (0..count)
        .map(|_| {
            let offset = reader.get_i16_be()? as usize;
            let (x, y, z) = (offset & 15, offset >> 4 & 15, offset >> 8 & 15);
            Ok((y << 8 | z << 4 | x, CompressedBlockEntity::read(reader)?))
        })
        .collect::<Result<_, ReadingError>>()?;
    Ok(Section {
        position: BlockPos::from_i64(position).0,
        blocks,
        block_entities,
    })
}

/// The block at an index of a section.
const fn block_at(section: Vector3<i32>, index: usize) -> BlockPos {
    let index = index as i32;
    BlockPos::new(
        section.x * 16 + (index & 15),
        section.y * 16 + (index >> 8),
        section.z * 16 + (index >> 4 & 15),
    )
}

/// `SetBlockBufferOperation`.
struct SetBlocks {
    player: Arc<Player>,
    client: ClientVersion,
    chunks: FxHashMap<Vector2<i32>, Vec<Section>>,
    loads: ChunkLoads,
    /// Whether the player may set the data of block entities.
    allow_nbt: bool,
    /// Whether data was left out because only operators can set it.
    needs_operator: bool,
}

impl SetBlocks {
    fn new(
        player: Arc<Player>,
        client: ClientVersion,
        sections: Vec<Section>,
        allow_nbt: bool,
    ) -> Self {
        let mut chunks: FxHashMap<_, Vec<Section>> = FxHashMap::default();
        for section in sections {
            let chunk = Vector2::new(section.position.x, section.position.z);
            chunks.entry(chunk).or_default().push(section);
        }
        Self {
            player,
            client,
            loads: ChunkLoads::new(chunks.keys().copied().collect()),
            chunks,
            allow_nbt,
            needs_operator: false,
        }
    }

    fn apply(&mut self, axiom: &Axiom, world: &Arc<World>, chunk: Vector2<i32>) {
        let sections = self.chunks.remove(&chunk).unwrap_or_default();
        let blocks = sections.iter().flat_map(|section| {
            section
                .blocks
                .iter()
                .map(|(index, state)| (block_at(section.position, index), state))
        });
        let Some(edit) = world.set_chunk_blocks(chunk, blocks) else {
            return;
        };
        let mut changed = edit.blocks > 0;
        if self.allow_nbt {
            for section in &sections {
                for (index, data) in &section.block_entities {
                    changed |= self.set_block_entity(axiom, world, section, *index, data);
                }
            }
        }
        if changed {
            chunk_changed(axiom, world, chunk, edit);
        }
    }

    fn set_block_entity(
        &mut self,
        axiom: &Axiom,
        world: &Arc<World>,
        section: &Section,
        index: usize,
        data: &CompressedBlockEntity,
    ) -> bool {
        let position = block_at(section.position, index);
        let Some(state) = section.blocks.get(index) else {
            return false;
        };
        if !state.to_block().has_block_entity() || !world.is_in_build_limit(position) {
            return false;
        }
        // `can_use_game_master_blocks` needs creative mode, but the editor uses spectator mode.
        if is_game_master_block(state.to_block())
            && self.player.permission_lvl.load() < PermissionLvl::Two
        {
            self.needs_operator = true;
            return false;
        }
        let Some(mut nbt) = data.decompress(axiom.config.allow_large_payloads) else {
            return false;
        };
        if let Some(id) = block_entity_id(state) {
            nbt.put_string("id", id);
            self.client.upgrade(DataFixType::BlockEntity, &mut nbt);
        }
        if world.get_block_entity(&position).is_none()
            && let Some(block_entity) = create_block_entity_for_state(state, position)
        {
            world.add_block_entity(block_entity);
        }
        world.load_block_entity_nbt(position, &nbt).is_some()
    }
}

impl Operation for SetBlocks {
    fn run(&mut self, axiom: &Axiom, world: &Arc<World>, deadline: Instant) -> bool {
        loop {
            let center = self.player.position().to_block_pos().chunk_position();
            let distance = axiom.config.max_chunk_load_distance;
            match self.loads.next(world, center, distance) {
                Next::Chunk(chunk) => {
                    self.apply(axiom, world, chunk);
                    world.release_chunk(chunk);
                }
                Next::Later => return false,
                Next::Done => break,
            }
            if Instant::now() >= deadline {
                return false;
            }
        }
        if self.needs_operator {
            let message = "Unable to set data for Game Master block since you don't have op";
            warn_player(&self.player, message.to_string());
        }
        true
    }
}

/// The biomes of single blocks. Only loaded chunks change.
struct SetBiomes {
    /// The ids by palette index. `None` for biomes this server doesn't have.
    palette: Vec<Option<u8>>,
    /// The palette index that changes nothing.
    default: u8,
    /// One palette index per block, `x` first, then `y`. Indices start at 1.
    sections: Vec<(Vector3<i32>, Box<[u8]>)>,
    /// Blocks per entry in every direction.
    scale: i32,
}

impl SetBiomes {
    fn read(reader: &mut &[u8], version: JavaMinecraftVersion) -> Result<Self, ReadingError> {
        let palette = (0..reader.get_u8()?)
            .map(|_| {
                let name = reader.get_str_bounded(MAX_NAME_LENGTH)?;
                let name = name.strip_prefix("minecraft:").unwrap_or(&name);
                Ok(Biome::from_name(name).map(|biome| biome.id))
            })
            .collect::<Result<_, ReadingError>>()?;
        let default = reader.get_u8()?;
        let sections = read_until_end(reader, |reader, position| {
            Ok((
                BlockPos::from_i64(position).0,
                reader.read_slice_borrowed(SECTION_VOLUME)?.into(),
            ))
        })?;
        Ok(Self {
            palette,
            default,
            sections,
            scale: if version < JavaMinecraftVersion::V_26_4 {
                OLD_BIOME_SIZE
            } else {
                1
            },
        })
    }

    /// The blocks of one section with their new biomes.
    fn blocks(&self, section: Vector3<i32>, entries: &[u8]) -> Vec<(BlockPos, u8)> {
        let scale = self.scale;
        let mut blocks = Vec::new();
        for (index, entry) in entries.iter().enumerate() {
            if *entry == self.default {
                continue;
            }
            let Some(Some(biome)) = usize::from(*entry)
                .checked_sub(1)
                .and_then(|entry| self.palette.get(entry))
            else {
                continue;
            };
            let index = index as i32;
            let start = Vector3::new(
                (section.x * 16 + (index & 15)) * scale,
                (section.y * 16 + (index >> 4 & 15)) * scale,
                (section.z * 16 + (index >> 8)) * scale,
            );
            for (x, y, z) in (0..scale.pow(3))
                .map(|block| (block % scale, block / scale % scale, block / scale / scale))
            {
                blocks.push((BlockPos::new(start.x + x, start.y + y, start.z + z), *biome));
            }
        }
        blocks
    }
}

impl Operation for SetBiomes {
    fn run(&mut self, axiom: &Axiom, world: &Arc<World>, deadline: Instant) -> bool {
        while let Some((section, entries)) = self.sections.pop() {
            let mut blocks = self.blocks(section, &entries);
            let chunk_of = |(position, _): &(BlockPos, u8)| position.chunk_position();
            blocks.sort_by_key(|block| {
                let chunk = chunk_of(block);
                (chunk.x, chunk.y)
            });
            for blocks in blocks.chunk_by(|a, b| chunk_of(a) == chunk_of(b)) {
                let chunk = chunk_of(&blocks[0]);
                if world.set_chunk_biomes(chunk, blocks.iter().copied()) == Some(true) {
                    chunk_changed(axiom, world, chunk, ChunkEdit::default());
                }
            }
            if Instant::now() >= deadline {
                break;
            }
        }
        self.sections.is_empty()
    }
}
