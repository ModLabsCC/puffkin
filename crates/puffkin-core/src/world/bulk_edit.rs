//! Edits of many blocks at once, without the updates and packets of single block changes.

use std::{
    sync::{Arc, PoisonError},
    time::{Duration, Instant},
};

use puffkin_data::BlockStateId;
use puffkin_protocol::java::client::play::CLightUpdate;
use puffkin_util::math::{position::BlockPos, vector2::Vector2};
use puffkin_world::{chunk::io::Dirtiable, lighting::LightEngine};
use rustc_hash::FxHashSet;
use tracing::error;

use super::World;
use crate::block::entities::create_block_entity_for_state;
use crate::custom_container::stays_on;
use crate::net::java::chunk_data::{ChunkLightExt, section_biomes};

/// What [`World::set_chunk_blocks`] changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChunkEdit {
    pub blocks: usize,
    /// Whether the light around some of the blocks has to be calculated again.
    pub light: bool,
}

/// Light is sent after this many ticks, even if some is still missing.
const LIGHT_DELAY: u32 = 100;

/// Chunks the clients have to get again after [`World::set_chunk_blocks`].
#[derive(Default)]
pub struct ChangedChunks {
    blocks: FxHashSet<Vector2<i32>>,
    /// Their light is out of date. They stay loaded until it is not.
    dark: FxHashSet<Vector2<i32>>,
    dark_ticks: u32,
    light: FxHashSet<Vector2<i32>>,
}

impl ChangedChunks {
    pub fn add(&mut self, world: &World, chunk: Vector2<i32>, edit: ChunkEdit) {
        self.blocks.insert(chunk);
        if edit.light && self.dark.insert(chunk) {
            world.hold_chunk(chunk);
        }
    }

    /// The chunks whose blocks were not sent yet.
    pub fn waiting_chunks(&self) -> impl Iterator<Item = Vector2<i32>> {
        self.blocks.iter().copied()
    }

    /// Whether nothing is left to send.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty() && self.dark.is_empty() && self.light.is_empty()
    }

    /// Whether some light is out of date, see [`World::finish_light`].
    #[must_use]
    pub fn is_dark(&self) -> bool {
        !self.dark.is_empty()
    }

    /// Sends up to `limit` chunks. Has to run every tick. `lit` tells that the light of the world
    /// is up to date.
    pub fn send(&mut self, world: &World, lit: bool, limit: usize) {
        if self.is_dark() {
            self.dark_ticks += 1;
        }
        if lit || self.dark_ticks >= LIGHT_DELAY {
            self.dark_ticks = 0;
            for chunk in self.dark.drain() {
                // Light reaches into the chunks around an edit.
                self.light.extend(
                    (-1..=1).flat_map(|x| {
                        (-1..=1).map(move |z| Vector2::new(chunk.x + x, chunk.y + z))
                    }),
                );
                world.release_chunk(chunk);
            }
        }
        let blocks = take(&mut self.blocks, limit);
        for chunk in &blocks {
            world.resend_chunk(*chunk);
        }
        for chunk in take(&mut self.light, limit - blocks.len()) {
            world.send_chunk_light(chunk);
        }
    }
}

fn take(chunks: &mut FxHashSet<Vector2<i32>>, limit: usize) -> Vec<Vector2<i32>> {
    let taken: Vec<_> = chunks.iter().copied().take(limit).collect();
    for chunk in &taken {
        chunks.remove(chunk);
    }
    taken
}

impl World {
    /// Works on waiting light for at most `time`. Returns whether all of it is up to date.
    pub fn finish_light(&self, time: Duration) -> bool {
        let engine = &self.level.light_engine;
        let started = Instant::now();
        while !engine.is_idle() && started.elapsed() < time {
            engine.drain_queued(&self.level);
        }
        engine.is_idle()
    }

    /// Writes blocks of one loaded chunk without callbacks, neighbour updates or packets. Block
    /// entities, points of interest and light follow the new blocks. The caller sends the chunk,
    /// for example with [`Self::resend_chunk`]. `None` if the chunk isn't loaded.
    pub fn set_chunk_blocks(
        self: &Arc<Self>,
        chunk_pos: Vector2<i32>,
        blocks: impl IntoIterator<Item = (BlockPos, BlockStateId)>,
    ) -> Option<ChunkEdit> {
        let chunk = self.level.read_chunk_sync(&chunk_pos, Arc::clone)?;
        self.notice_saved_containers(&chunk);
        // One result per block, so the batch must not skip any.
        let blocks: Vec<_> = blocks
            .into_iter()
            .filter(|(pos, _)| self.is_in_build_limit(*pos) && pos.chunk_position() == chunk_pos)
            .collect();
        let replaced = chunk.set_blocks_batch(blocks.iter().map(|(pos, state)| {
            (
                (pos.0.x & 15) as usize,
                pos.0.y,
                (pos.0.z & 15) as usize,
                *state,
            )
        }));

        let mut edit = ChunkEdit::default();
        for ((pos, state), (.., old)) in blocks.iter().zip(replaced) {
            if old == *state {
                continue;
            }
            self.count_block_change(pos);
            self.breaking_rules.on_block_changed(pos, old, *state);
            (self.block_displays).on_block_changed(&self.level, pos, old, *state);
            edit.blocks += 1;
            self.replace_block_entity(pos, old, *state);
            self.update_poi(pos, old, *state);
            if LightEngine::has_different_light_properties(old.to_state(), state.to_state()) {
                edit.light = true;
                self.level.light_engine.update_lighting_at(*pos);
            }
        }
        Some(edit)
    }

    fn replace_block_entity(&self, pos: &BlockPos, old: BlockStateId, new: BlockStateId) {
        let old_block = old.to_block();
        let new_block = new.to_block();
        if old_block.has_block_entity() {
            self.count_block_entity_change(pos);
        }
        if old_block == new_block {
            return;
        }
        if old_block.has_block_entity()
            && !self
                .block_registry
                .get_puffkin_block(new_block.id)
                .is_some_and(|block| block.should_changed_state_keep_block_entity(old_block))
            || self.get_custom_container(pos).is_some() && !stays_on(old_block, new_block)
        {
            self.remove_block_entity(pos);
        }
        if new_block.has_block_entity()
            && self.get_block_entity(pos).is_none()
            && let Some(entity) = create_block_entity_for_state(new, *pos)
        {
            self.add_block_entity(entity);
        }
    }

    /// Sets the biomes of single blocks in one loaded chunk without sending them. Returns
    /// whether any changed, or `None` if the chunk isn't loaded.
    pub fn set_chunk_biomes(
        &self,
        chunk_pos: Vector2<i32>,
        biomes: impl IntoIterator<Item = (BlockPos, u8)>,
    ) -> Option<bool> {
        let chunk = self.level.read_chunk_sync(&chunk_pos, Arc::clone)?;
        let changed = chunk.section.set_block_biomes(
            || section_biomes(&chunk, &self.level),
            biomes.into_iter().map(|(pos, biome)| {
                (
                    (pos.0.x & 15) as usize,
                    pos.0.y,
                    (pos.0.z & 15) as usize,
                    biome,
                )
            }),
        );
        if changed {
            chunk.mark_dirty(true);
        }
        Some(changed)
    }

    /// Sends a loaded chunk again to every player who has it.
    pub fn resend_chunk(&self, chunk_pos: Vector2<i32>) {
        for player in self.players.load().iter() {
            if player
                .watched_section
                .load()
                .is_within_distance(chunk_pos.x, chunk_pos.y)
            {
                player
                    .chunk_sender
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .enqueue_chunk(chunk_pos);
            }
        }
    }

    /// Sends the light of a loaded chunk to every player who has it.
    pub fn send_chunk_light(&self, chunk_pos: Vector2<i32>) {
        let Some(chunk) = self.level.read_chunk_sync(&chunk_pos, Arc::clone) else {
            return;
        };
        match CLightUpdate::from_chunk(&chunk, self.dimension.has_skylight) {
            Ok(packet) => self.broadcast_to_chunk(chunk_pos, &packet),
            Err(error) => error!(
                "Failed to send the light of chunk ({}, {}): {error}",
                chunk_pos.x, chunk_pos.y
            ),
        }
    }
}
