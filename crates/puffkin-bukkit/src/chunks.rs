//! Loading chunks, and reading and writing whole sections of them.

use std::{
    collections::HashSet,
    sync::{Arc, PoisonError, atomic::Ordering},
};

use puffkin_core::net::java::{CChunkData, chunk_data::section_biomes};
use puffkin_data::{BlockStateId, packet::CURRENT_MC_VERSION};
use puffkin_nbt::compound::NbtCompound;
use puffkin_util::math::{position::BlockPos, vector2::Vector2};
use puffkin_world::{
    biome::cached_chunk_resolver::CachedChunkBiomeResolver,
    chunk::{ChunkData, io::Dirtiable, palette::BlockPalette},
    level::{ChunkSaveHook, Level, SyncChunk},
};
use soulshale_abi::{
    Status, WorldHandle, block_state,
    blocks::set_mode,
    chunks::{ChunkData as Batch, chunk_state},
    status,
};
use soulshale_plugin_host::api::{
    self, Caller, Error, Result,
    chunks::{
        ChunkCaptured, ChunkRead, ChunkWrite, SectionRead, add_capture, read_batch, take_capture,
        write_batch,
    },
};

use tokio::runtime::Handle;

use crate::{convert, main_thread, registry, server::GameServer, world::WorldView};

pub const BIOMES: &str = "minecraft:worldgen/biome";
/// Biomes a section keeps, one for each cell of 4×4×4 blocks.
const CELLS: usize = 64;

/// `x` in the low half, `z` in the high half.
fn packed(pos: Vector2<i32>) -> i64 {
    i64::from(pos.x) & 0xffff_ffff | i64::from(pos.y) << 32
}

impl WorldView {
    pub fn load_chunk(&self, pos: Vector2<i32>) -> Result<()> {
        if self.world.level.is_chunk_loaded(&pos) {
            return Ok(());
        }
        let level = self.world.level.clone();
        main_thread::wait(async move { level.try_get_or_fetch_chunk(pos, Arc::clone).await })
            .map(|_| ())
            .ok_or_else(|| Error::new(status::ERROR, "the chunk can't be loaded"))
    }

    pub fn chunk(&self, pos: Vector2<i32>) -> Result<SyncChunk> {
        self.world
            .level
            .read_chunk_sync(&pos, Arc::clone)
            .ok_or_else(|| Error::code(status::NOT_LOADED))
    }

    /// Saves changed biomes and shows them to the players.
    pub fn biomes_changed(&self, chunk: &SyncChunk) {
        chunk.mark_dirty(true);
        self.send_again(chunk);
    }

    fn send_again(&self, chunk: &SyncChunk) {
        self.world.refresh_saved_block_entities(chunk);
        let biomes = section_biomes(chunk, &self.world.level);
        let packet = CChunkData::new(chunk, &biomes, self.world.dimension.has_skylight);
        self.world
            .broadcast_to_chunk_except(Vector2::new(chunk.x, chunk.z), &[], &packet);
    }

    fn read_sections(&self, batch: &mut ChunkRead<'_>) -> Result<()> {
        let pos = Vector2::new(batch.x, batch.z);
        if batch.load {
            self.load_chunk(pos)?;
        }
        let chunk = self.chunk(pos)?;
        for section in &mut batch.sections {
            let index = section_index(&chunk, section.y)?;
            chunk
                .section
                .with_blocks(|blocks| read_blocks(&blocks[index], section));
            let Some(out) = section.biomes.as_deref_mut() else {
                continue;
            };
            let biomes: Vec<u8> = if out.len() == CELLS {
                chunk
                    .section
                    .biome_sections
                    .read()
                    .unwrap_or_else(PoisonError::into_inner)[index]
                    .iter()
                    .collect()
            } else {
                let level = &self.world.level;
                CachedChunkBiomeResolver::new(&chunk, &level.loaded_chunks, level.biome_zoom_seed())
                    .fill_section(index)
                    .iter()
                    .collect()
            };
            for (out, biome) in out.iter_mut().zip(biomes) {
                *out = biome.into();
            }
        }
        if let Some(entities) = &mut batch.block_entities {
            for pos in self.block_entity_positions(&chunk) {
                // One that was removed meanwhile has nothing to show
                if let Ok(nbt) = self.block_entity(&pos) {
                    entities.push(to_host(nbt)?);
                }
            }
        }
        Ok(())
    }

    fn block_entity_positions(&self, chunk: &ChunkData) -> HashSet<BlockPos> {
        let mut found: HashSet<_> = self
            .world
            .block_entities
            .get(&Vector2::new(chunk.x, chunk.z))
            .map(|live| live.keys().copied().collect())
            .unwrap_or_default();
        found.extend(
            chunk
                .pending_block_entities
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .keys()
                .copied(),
        );
        found
    }

    /// Checks everything first, so a refused batch changes nothing.
    fn write_sections(&self, batch: &ChunkWrite<'_>) -> Result<u32> {
        let pos = Vector2::new(batch.x, batch.z);
        if batch.load {
            self.load_chunk(pos)?;
        }
        let chunk = self.chunk(pos)?;
        let mut sections = Vec::with_capacity(batch.sections.len());
        for section in &batch.sections {
            let index = section_index(&chunk, section.y)?;
            let palette = section
                .palette
                .iter()
                .map(|state| match *state {
                    block_state::NONE => Ok(None),
                    state => registry::state(state).map(|state| Some(state.id)),
                })
                .collect::<Result<Vec<_>>>()?;
            let biomes = section
                .biomes
                .map(|biomes| self.cells(biomes))
                .transpose()?;
            sections.push((index, section, palette, biomes));
        }
        let entities = batch
            .block_entities
            .iter()
            .map(|entity| {
                let nbt = from_host(entity)?;
                position_in(&nbt, pos)
                    .map(|pos| (pos, nbt))
                    .ok_or_else(|| Error::invalid("a block entity outside the chunk"))
            })
            .collect::<Result<Vec<_>>>()?;

        let flags = crate::blocks::block_flags(if batch.update {
            0
        } else {
            set_mode::NO_PHYSICS | set_mode::SKIP_BLOCK_ENTITY_DROPS
        });
        let mut changed = 0;
        let mut new_biomes = false;
        for (index, section, palette, biomes) in sections {
            for (block, state) in section.indices.into_iter().flatten().enumerate() {
                let Some(state) = palette[usize::from(*state)] else {
                    continue;
                };
                let (x, y, z) = (block & 15, block >> 8, block >> 4 & 15);
                let pos = BlockPos::new(
                    (pos.x << 4) + x as i32,
                    (section.y << 4) + y as i32,
                    (pos.y << 4) + z as i32,
                );
                changed += u32::from(self.set_block(&pos, state, flags)?);
            }
            for (cell, biome) in biomes.into_iter().flatten().enumerate() {
                if let Some(biome) = biome {
                    let (x, y, z) = (cell & 3, cell >> 4, cell >> 2 & 3);
                    chunk.section.set_relative_biome(x, index * 4 + y, z, biome);
                    new_biomes = true;
                }
            }
        }
        for (pos, nbt) in entities {
            // Only where the new block has one
            let _ = if batch.replace_block_entities {
                self.load_block_entity(pos, nbt)
            } else {
                self.merge_block_entity(pos, &nbt)
            };
        }
        if new_biomes {
            self.biomes_changed(&chunk);
        }
        Ok(changed)
    }

    /// The biome of each cell of a section from one per cell or per block, `None` to keep it.
    fn cells(&self, biomes: &[u32]) -> Result<Vec<Option<u8>>> {
        let step = biomes.len() / CELLS;
        (0..CELLS)
            .map(|cell| {
                let (x, y, z) = (cell & 3, cell >> 4, cell >> 2 & 3);
                let biome = if step == 1 {
                    biomes[cell]
                } else {
                    biomes[((y * 16 + z) * 16 + x) * 4]
                };
                if biome == u32::MAX {
                    return Ok(None);
                }
                self.game
                    .server
                    .datapack_manager
                    .get_dynamic_registry_entry_id(BIOMES, biome)
                    .and_then(|_| u8::try_from(biome).ok())
                    .map(Some)
                    .ok_or_else(|| Error::not_found("no such biome"))
            })
            .collect()
    }
}

fn section_index(chunk: &ChunkData, y: i32) -> Result<usize> {
    y.checked_sub(chunk.section.min_y >> 4)
        .and_then(|index| usize::try_from(index).ok())
        .filter(|index| *index < chunk.section.count)
        .ok_or_else(|| Error::invalid("the section is outside the world"))
}

/// Lists the section's different states and points each block to its own.
fn read_blocks(blocks: &BlockPalette, section: &mut SectionRead<'_>) {
    let mut palette: Vec<BlockStateId> = Vec::new();
    let mut current = 0;
    for (index, state) in section.indices.iter_mut().zip(blocks.iter()) {
        if palette.get(current) != Some(&state) {
            current = palette
                .iter()
                .position(|known| *known == state)
                .unwrap_or_else(|| {
                    palette.push(state);
                    palette.len() - 1
                });
        }
        *index = current as u16;
    }
    section.palette_len = convert::count(palette.len());
    for (out, state) in section.palette.iter_mut().zip(palette) {
        *out = state.as_u16().into();
    }
}

fn position_in(nbt: &NbtCompound, chunk: Vector2<i32>) -> Option<BlockPos> {
    let pos = BlockPos::new(nbt.get_int("x")?, nbt.get_int("y")?, nbt.get_int("z")?);
    (pos.chunk_position() == chunk).then_some(pos)
}

fn to_host(nbt: NbtCompound) -> Result<soulshale_nbt::Compound> {
    soulshale_nbt::read::read_named(
        &mut convert::nbt_bytes(nbt).as_slice(),
        &mut soulshale_nbt::Budget::file(),
    )
    .map_err(|_| Error::new(status::ERROR, "the block entity can't be read"))
}

fn from_host(nbt: &soulshale_nbt::Compound) -> Result<NbtCompound> {
    let mut bytes = Vec::new();
    soulshale_nbt::write::write_named("", nbt, &mut bytes)
        .map_err(|_| Error::invalid("the block entity can't be written"))?;
    convert::nbt(&bytes)
}

/// A chunk as it was when a plugin asked for its data, or where to find it.
struct Captured {
    runtime: Handle,
    level: Arc<Level>,
    pos: Vector2<i32>,
    chunk: Option<SyncChunk>,
}

impl ChunkCaptured for Captured {
    fn nbt(self: Box<Self>) -> std::result::Result<Option<Vec<u8>>, Status> {
        let Self {
            runtime,
            level,
            pos,
            chunk,
        } = *self;
        let saved = async move {
            if level.is_chunk_generated(pos).await {
                level.try_get_or_fetch_chunk(pos, Arc::clone).await
            } else {
                None
            }
        };
        let chunk = match chunk {
            Some(chunk) => Some(chunk),
            None if main_thread::is_current() => main_thread::wait(saved),
            None => runtime.block_on(saved),
        };
        chunk
            .map(|chunk| chunk.internal_to_bytes().map(|bytes| bytes.to_vec()))
            .transpose()
            .map_err(|error| {
                tracing::error!("Failed to serialize a chunk for a plugin: {error}");
                status::ERROR
            })
    }
}

impl api::ChunksGlobal for GameServer {
    fn capture_nbt(&self, _: &Caller<'_>, capture: u64) -> Result<Vec<u8>> {
        take_capture(capture)
            .ok_or_else(|| Error::not_found("no such capture"))?
            .nbt()
            .map_err(Error::code)?
            .ok_or_else(|| Error::not_found("the chunk was never saved"))
    }
}

impl api::ChunksRead for WorldView {
    fn capture(&self, _: WorldHandle, x: i32, z: i32) -> Result<u64> {
        let pos = Vector2::new(x, z);
        let chunk = self.chunk(pos).ok();
        if let Some(chunk) = &chunk {
            self.world.before_chunk_save(chunk, false);
        }
        add_capture(Box::new(Captured {
            runtime: self.game.server.runtime.clone(),
            level: self.world.level.clone(),
            pos,
            chunk,
        }))
    }

    fn state(&self, _: WorldHandle, x: i32, z: i32) -> Result<u32> {
        let pos = Vector2::new(x, z);
        Ok(if !self.world.level.is_chunk_loaded(&pos) {
            chunk_state::UNLOADED
        } else if self
            .world
            .active_chunks
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(&pos)
        {
            chunk_state::ENTITY_TICKING
        } else {
            chunk_state::FULL
        })
    }

    fn loaded(&self, _: WorldHandle, out: &mut dyn FnMut(&i64)) -> Result<()> {
        // Collected first: `out` may read a chunk and with it the same map
        let loaded: Vec<_> = self
            .world
            .level
            .loaded_chunks
            .iter()
            .map(|chunk| packed(*chunk.key()))
            .collect();
        loaded.iter().for_each(out);
        Ok(())
    }

    fn is_force_loaded(&self, _: WorldHandle, x: i32, z: i32) -> Result<bool> {
        Ok(self
            .world
            .forced_chunks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(&Vector2::new(x, z)))
    }

    fn force_loaded(&self, _: WorldHandle, out: &mut dyn FnMut(&i64)) -> Result<()> {
        let forced: Vec<_> = self
            .world
            .forced_chunks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .map(|pos| packed(*pos))
            .collect();
        forced.iter().for_each(out);
        Ok(())
    }

    fn packet_data(&self, _: WorldHandle, x: i32, z: i32) -> Result<Vec<u8>> {
        let chunk = self.chunk(Vector2::new(x, z))?;
        self.world.refresh_saved_block_entities(&chunk);
        let biomes = section_biomes(&chunk, &self.world.level);
        let mut out = Vec::new();
        CChunkData::new(&chunk, &biomes, self.world.dimension.has_skylight)
            .write_chunk_data(&mut out, &CURRENT_MC_VERSION)
            .map_err(|e| Error::new(status::ERROR, e.to_string()))?;
        Ok(out)
    }
}

impl api::ChunksWrite for WorldView {
    fn read(&mut self, _: WorldHandle, data: &mut Batch) -> Result<()> {
        // SAFETY: the record is the plugin's own and valid for its call.
        unsafe { read_batch(data, |batch| self.read_sections(batch)) }
    }

    fn write(&mut self, _: WorldHandle, data: &mut Batch) -> Result<()> {
        // SAFETY: as above.
        unsafe { write_batch(data, |batch| self.write_sections(batch)) }
    }

    fn load(&mut self, _: WorldHandle, x: i32, z: i32) -> Result<()> {
        self.load_chunk(Vector2::new(x, z))
    }

    fn set_ticket(&mut self, world: WorldHandle, x: i32, z: i32, held: bool) -> Result<()> {
        let pos = Vector2::new(x, z);
        let ticket = (world.index, pos);
        let mut tickets = self
            .game
            .chunk_tickets
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if held {
            if tickets.insert(ticket) {
                self.world.hold_chunk(pos);
            }
        } else if tickets.remove(&ticket) {
            self.world.release_chunk(pos);
        }
        Ok(())
    }

    fn refresh(&mut self, _: WorldHandle, x: i32, z: i32) -> Result<bool> {
        let Ok(chunk) = self.chunk(Vector2::new(x, z)) else {
            return Ok(false);
        };
        self.send_again(&chunk);
        Ok(true)
    }

    fn set_inhabited_time(&mut self, _: WorldHandle, x: i32, z: i32, ticks: i64) -> Result<()> {
        let ticks = u64::try_from(ticks).map_err(|_| Error::invalid("a negative time"))?;
        let chunk = self.chunk(Vector2::new(x, z))?;
        chunk.inhabited_time.store(ticks, Ordering::Relaxed);
        chunk.mark_dirty(true);
        Ok(())
    }

    fn set_force_loaded(&mut self, _: WorldHandle, x: i32, z: i32, loaded: bool) -> Result<()> {
        let pos = Vector2::new(x, z);
        let changed = {
            let mut forced = self
                .world
                .forced_chunks
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if loaded {
                forced.insert(pos)
            } else {
                forced.remove(&pos)
            }
        };
        if changed {
            let mut loading = self
                .world
                .level
                .chunk_loading
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if loaded {
                loading.add_force_ticket(pos);
            } else {
                loading.remove_force_ticket(pos);
            }
            loading.send_change();
            drop(loading);
            self.world.update_active_chunks();
        }
        Ok(())
    }
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "a test may panic")]
mod tests {
    use super::*;

    #[test]
    fn a_section_reads_back_as_palette_and_indices() {
        let states = [0, 1, 9].map(|id| BlockStateId::new(id).unwrap());
        let mut blocks = BlockPalette::default();
        blocks.set(3, 0, 0, states[1]);
        blocks.set(0, 2, 5, states[2]);
        let mut palette = vec![0; 4096];
        let mut indices = vec![0; 4096];
        let mut section = SectionRead {
            y: 0,
            palette: &mut palette,
            palette_len: 0,
            indices: &mut indices,
            biomes: None,
        };
        read_blocks(&blocks, &mut section);

        assert_eq!(section.palette_len, 3);
        assert_eq!(palette[..3], [0, 1, 9]);
        assert_eq!(indices.iter().filter(|index| **index != 0).count(), 2);
        assert_eq!(indices[3], 1);
        assert_eq!(indices[(2 * 16 + 5) * 16], 2);
    }

    #[test]
    fn negative_chunks_keep_both_coordinates() {
        assert_eq!(packed(Vector2::new(-1, 0)), 0xffff_ffff);
        assert_eq!(packed(Vector2::new(0, -1)), -1 << 32);
        assert_eq!(packed(Vector2::new(-2, -3)), (-3 << 32) | 0xffff_fffe);
    }
}
