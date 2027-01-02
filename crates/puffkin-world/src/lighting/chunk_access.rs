//! Runtime chunk cursor. Memoizes the last `DashMap` lookup.

use crate::chunk::io::Dirtiable;
use crate::chunk::palette::BlockPalette;
use crate::chunk::{ChunkData, ChunkLight};
use crate::level::Level;
use crate::lighting::engine::LightProvider;
use puffkin_data::BlockStateId;
use puffkin_data::{Block, BlockDirection};
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector2::Vector2;
use puffkin_util::math::vector3::Vector3;
use rustc_hash::FxHashSet;
use std::sync::Arc;

#[derive(Clone, Copy)]
pub(super) enum VerticalInChunk {
    Below,
    Inside {
        section_index: usize,
        y_in_section: usize,
        local_x: usize,
        local_z: usize,
    },
    Above,
}

pub(super) const fn vertical_in(chunk: &ChunkData, relative: &Vector3<i32>) -> VerticalInChunk {
    let rel_y = relative.y - chunk.section.min_y;
    if rel_y < 0 {
        return VerticalInChunk::Below;
    }
    let section_index = (rel_y as usize) / BlockPalette::SIZE;
    if section_index >= chunk.section.count {
        return VerticalInChunk::Above;
    }
    VerticalInChunk::Inside {
        section_index,
        y_in_section: (rel_y as usize) % BlockPalette::SIZE,
        local_x: relative.x as usize,
        local_z: relative.z as usize,
    }
}

type ChunkMemo = Option<(Vector2<i32>, Option<Arc<ChunkData>>)>;

/// Holds `Arc<ChunkData>`, not a `DashMap` guard (deadlock vs waiting writers).
pub(super) struct ChunkCursor<'a> {
    pub(super) level: &'a Level,
    /// Vanilla `LightEngine.getChunk` keeps the last two chunks: a flood along a border
    /// alternates between two, and a single slot would miss on every step. Most recent first.
    memo: [ChunkMemo; 2],
    /// The sections whose light [`Self::with_chunk`] changed, if somebody wants to know.
    pub(super) changed: Option<FxHashSet<Vector3<i32>>>,
}

impl<'a> ChunkCursor<'a> {
    pub(super) const fn new(level: &'a Level) -> Self {
        Self {
            level,
            memo: [None, None],
            changed: None,
        }
    }

    pub(super) fn chunk_at(&mut self, chunk_pos: Vector2<i32>) -> Option<&Arc<ChunkData>> {
        let holds = |memo: &ChunkMemo| matches!(memo, Some((cached, _)) if *cached == chunk_pos);
        if !holds(&self.memo[0]) {
            if holds(&self.memo[1]) {
                self.memo.swap(0, 1);
            } else {
                let chunk = self
                    .level
                    .loaded_chunks
                    .get(&chunk_pos)
                    .map(|entry| entry.value().clone());
                self.memo[1] = self.memo[0].replace((chunk_pos, chunk));
            }
        }
        self.memo[0].as_ref().and_then(|(_, chunk)| chunk.as_ref())
    }

    pub(super) fn chunk_for(&mut self, pos: &BlockPos) -> Option<&Arc<ChunkData>> {
        let (chunk_pos, _) = pos.chunk_and_chunk_relative_position();
        self.chunk_at(chunk_pos)
    }

    pub(super) fn resolve(&mut self, pos: &BlockPos) -> Option<(&Arc<ChunkData>, VerticalInChunk)> {
        let (chunk_pos, relative) = pos.chunk_and_chunk_relative_position();
        let chunk = self.chunk_at(chunk_pos)?;
        let cell = vertical_in(chunk, &relative);
        Some((chunk, cell))
    }

    /// Runs `f` with the light and the blocks of a chunk locked, if it is loaded.
    pub(super) fn with_chunk<R>(
        &mut self,
        chunk_pos: Vector2<i32>,
        f: impl FnOnce(&mut LockedChunk<'_>) -> R,
    ) -> Option<R> {
        let chunk = self.chunk_at(chunk_pos)?;
        let first_section = chunk.section.min_y / BlockPalette::SIZE as i32;
        let (result, changed) = LockedChunk::with_changes(chunk, f);
        if let Some((lowest, highest)) = changed
            && let Some(sections) = &mut self.changed
        {
            sections.extend(
                (lowest..=highest).map(|index| {
                    Vector3::new(chunk_pos.x, first_section + index as i32, chunk_pos.y)
                }),
            );
        }
        Some(result)
    }

    pub(super) fn sky_light(&mut self, pos: &BlockPos) -> u8 {
        self.resolve(pos)
            .map_or(0, |(chunk, cell)| Self::sky_light_at(chunk, cell))
    }

    pub(super) fn block_light(&mut self, pos: &BlockPos) -> Option<u8> {
        self.resolve(pos)
            .and_then(|(chunk, cell)| Self::block_light_at(chunk, cell))
    }

    pub(super) fn block_state(&mut self, pos: &BlockPos) -> &'static puffkin_data::BlockState {
        self.resolve(pos)
            .map_or(Block::VOID_AIR.default_state, |(chunk, cell)| {
                Self::block_state_at(chunk, cell)
            })
    }

    pub(super) fn set_sky_light(&mut self, pos: &BlockPos, light_level: u8) -> bool {
        self.resolve(pos)
            .is_some_and(|(chunk, cell)| Self::write_light_at(chunk, cell, light_level, false))
    }

    pub(super) fn set_block_light(&mut self, pos: &BlockPos, light_level: u8) -> bool {
        self.resolve(pos)
            .is_some_and(|(chunk, cell)| Self::write_light_at(chunk, cell, light_level, true))
    }

    pub(super) fn block_state_at(
        chunk: &ChunkData,
        cell: VerticalInChunk,
    ) -> &'static puffkin_data::BlockState {
        Self::state_id_at(chunk, cell).to_state()
    }

    pub(super) fn state_id_at(chunk: &ChunkData, cell: VerticalInChunk) -> BlockStateId {
        let VerticalInChunk::Inside {
            section_index,
            y_in_section,
            local_x,
            local_z,
        } = cell
        else {
            return Block::VOID_AIR.default_state.id;
        };
        chunk.section.with_blocks(|sections| {
            sections
                .get(section_index)
                .map_or(Block::VOID_AIR.default_state.id, |section| {
                    section.get(local_x, y_in_section, local_z)
                })
        })
    }

    pub(super) fn sky_light_at(chunk: &ChunkData, cell: VerticalInChunk) -> u8 {
        match cell {
            // Vanilla: below world = 0, above = 15.
            VerticalInChunk::Below => 0,
            VerticalInChunk::Above => 15,
            VerticalInChunk::Inside {
                section_index,
                y_in_section,
                local_x,
                local_z,
            } => chunk
                .light_engine
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .sky_light
                .get(section_index)
                .map_or(15, |s| s.get(local_x, y_in_section, local_z)),
        }
    }

    pub(super) fn block_light_at(chunk: &ChunkData, cell: VerticalInChunk) -> Option<u8> {
        let VerticalInChunk::Inside {
            section_index,
            y_in_section,
            local_x,
            local_z,
        } = cell
        else {
            return None;
        };
        chunk
            .light_engine
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .block_light
            .get(section_index)
            .map(|section| section.get(local_x, y_in_section, local_z))
    }

    pub(super) fn write_light_at(
        chunk: &ChunkData,
        cell: VerticalInChunk,
        light_level: u8,
        block_light: bool,
    ) -> bool {
        let VerticalInChunk::Inside {
            section_index,
            y_in_section,
            local_x,
            local_z,
        } = cell
        else {
            return false;
        };
        let mut light_engine = chunk
            .light_engine
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let sections = if block_light {
            &mut light_engine.block_light
        } else {
            &mut light_engine.sky_light
        };
        let Some(section) = sections.get_mut(section_index) else {
            return false;
        };
        section.set(local_x, y_in_section, local_z, light_level);
        drop(light_engine);

        if !chunk.is_dirty() {
            chunk.mark_dirty(true);
        }
        true
    }
}

/// A chunk whose light and blocks are locked, so that a flood does not lock them for every cell.
pub(super) struct LockedChunk<'a> {
    chunk: &'a ChunkData,
    light: &'a mut ChunkLight,
    blocks: &'a [BlockPalette],
    /// The lowest and the highest section whose light changed.
    changed: Option<(usize, usize)>,
}

impl LockedChunk<'_> {
    /// Runs `f` with `chunk` locked. Lock order: light then section.
    pub(super) fn with<R>(chunk: &ChunkData, f: impl FnOnce(&mut LockedChunk<'_>) -> R) -> R {
        Self::with_changes(chunk, f).0
    }

    /// Like [`Self::with`]. Also returns the lowest and the highest section that `f` changed.
    fn with_changes<R>(
        chunk: &ChunkData,
        f: impl FnOnce(&mut LockedChunk<'_>) -> R,
    ) -> (R, Option<(usize, usize)>) {
        let mut light = chunk
            .light_engine
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let (result, changed) = chunk.section.with_blocks(|blocks| {
            let mut locked = LockedChunk {
                chunk,
                light: &mut light,
                blocks,
                changed: None,
            };
            let result = f(&mut locked);
            (result, locked.changed)
        });
        drop(light);
        if changed.is_some() && !chunk.is_dirty() {
            chunk.mark_dirty(true);
        }
        (result, changed)
    }

    pub(super) const fn cell(&self, relative: &Vector3<i32>) -> VerticalInChunk {
        vertical_in(self.chunk, relative)
    }

    pub(super) fn state_id(&self, cell: VerticalInChunk) -> BlockStateId {
        let VerticalInChunk::Inside {
            section_index,
            y_in_section,
            local_x,
            local_z,
        } = cell
        else {
            return Block::VOID_AIR.default_state.id;
        };
        self.blocks
            .get(section_index)
            .map_or(Block::VOID_AIR.default_state.id, |section| {
                section.get(local_x, y_in_section, local_z)
            })
    }

    /// `None` above and below the world and in a missing section, where nothing can be written.
    pub(super) fn stored_level<P: LightProvider>(&mut self, cell: VerticalInChunk) -> Option<u8> {
        let VerticalInChunk::Inside {
            section_index,
            y_in_section,
            local_x,
            local_z,
        } = cell
        else {
            return None;
        };
        P::level_sections_mut(self.light)
            .get(section_index)
            .map(|section| section.get(local_x, y_in_section, local_z))
    }

    /// Below the world it is dark. Above it, and in a missing section, the level reads as
    /// `P::PROTO_MISSING`.
    pub(super) fn level<P: LightProvider>(&mut self, cell: VerticalInChunk) -> u8 {
        if matches!(cell, VerticalInChunk::Below) {
            return 0;
        }
        self.stored_level::<P>(cell).unwrap_or(P::PROTO_MISSING)
    }

    /// Returns whether the write landed.
    pub(super) fn set_level<P: LightProvider>(&mut self, cell: VerticalInChunk, level: u8) -> bool {
        let VerticalInChunk::Inside {
            section_index,
            y_in_section,
            local_x,
            local_z,
        } = cell
        else {
            return false;
        };
        let Some(section) = P::level_sections_mut(self.light).get_mut(section_index) else {
            return false;
        };
        section.set(local_x, y_in_section, local_z, level);
        let (lowest, highest) = self.changed.unwrap_or((section_index, section_index));
        self.changed = Some((lowest.min(section_index), highest.max(section_index)));
        true
    }

    /// Applies [`LightProvider::raised_level`] to a cell and returns its new level, if any.
    pub(super) fn raise<P: LightProvider>(
        &mut self,
        cell: VerticalInChunk,
        from: BlockStateId,
        dir: BlockDirection,
        incoming: u8,
    ) -> Option<u8> {
        let stored = self.stored_level::<P>(cell)?;
        let new_level = P::raised_level(stored, incoming, from, dir, || self.state_id(cell))?;
        self.set_level::<P>(cell, new_level);
        Some(new_level)
    }
}
