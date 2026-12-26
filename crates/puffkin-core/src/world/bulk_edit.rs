//! Edits of many blocks at once, without the updates and packets of single block changes.

use std::sync::{Arc, PoisonError};

use puffkin_data::BlockStateId;
use puffkin_protocol::java::client::play::CLightUpdate;
use puffkin_util::math::{position::BlockPos, vector2::Vector2};
use puffkin_world::{chunk::io::Dirtiable, lighting::LightEngine};
use tracing::error;

use super::World;
use crate::block::entities::create_block_entity_for_state;
use crate::net::java::chunk_data::{ChunkLightExt, section_biomes};

/// What [`World::set_chunk_blocks`] changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChunkEdit {
    pub blocks: usize,
    /// Whether the light around some of the blocks has to be calculated again.
    pub light: bool,
}

impl World {
    /// Writes blocks of one loaded chunk without callbacks, neighbour updates or packets. Block
    /// entities, points of interest and light follow the new blocks. The caller sends the chunk,
    /// for example with [`Self::resend_chunk`]. `None` if the chunk isn't loaded.
    pub fn set_chunk_blocks(
        self: &Arc<Self>,
        chunk_pos: Vector2<i32>,
        blocks: impl IntoIterator<Item = (BlockPos, BlockStateId)>,
    ) -> Option<ChunkEdit> {
        let chunk = self.level.read_chunk_sync(&chunk_pos, Arc::clone)?;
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
        if old_block == new_block {
            return;
        }
        if old_block.has_block_entity()
            && !self
                .block_registry
                .get_puffkin_block(new_block.id)
                .is_some_and(|block| block.should_changed_state_keep_block_entity(old_block))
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
