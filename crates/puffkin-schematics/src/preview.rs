//! Shows a player a schematic that is not placed yet.
//!
//! Only their client knows the blocks. A glowing box around them shows the size.

use std::sync::{Arc, PoisonError};

use puffkin_core::{
    entity::{Entity, EntityBase, decoration::display::BlockDisplayEntity, player::Player},
    net::ClientPlatform,
    world::World,
};
use puffkin_data::{Block, BlockStateId, entity::EntityType, packet::CURRENT_MC_VERSION};
use puffkin_protocol::{
    VarInt,
    java::client::play::{CMultiBlockUpdate, CRemoveEntities, CSetEntityMetadata},
};
use puffkin_util::math::{position::BlockPos, vector2::Vector2, vector3::Vector3};
use rustc_hash::{FxHashMap, FxHashSet};

use crate::placement::PlacedBlocks;

/// Blocks to send per tick, so that neither the connection nor the client gets stuck.
const MAX_BLOCKS: usize = 16 * 1024;
/// How far the box is around the blocks, so that they don't flicker.
const MARGIN: f64 = 0.02;
/// In units of 64 blocks.
const VIEW_RANGE: f32 = 64.0;

pub struct Preview {
    pub name: String,
    pub world: Arc<World>,
    pub blocks: PlacedBlocks,
    /// The sections of the schematic in each chunk of the world.
    chunks: FxHashMap<Vector2<i32>, Vec<Vector3<i32>>>,
    /// Chunks in which the client has the blocks of the schematic.
    shown: FxHashSet<Vector2<i32>>,
    frame: Arc<BlockDisplayEntity>,
    is_frame_shown: bool,
}

impl Preview {
    pub fn new(name: String, world: Arc<World>, blocks: PlacedBlocks) -> Self {
        let mut chunks: FxHashMap<_, Vec<_>> = FxHashMap::default();
        for section in blocks.schematic.sections() {
            for chunk in blocks.chunks_of(section) {
                chunks.entry(chunk).or_default().push(section);
            }
        }
        let frame = frame(&world, &blocks);
        Self {
            name,
            world,
            blocks,
            chunks,
            shown: FxHashSet::default(),
            frame,
            is_frame_shown: false,
        }
    }

    /// Sends blocks to a player who can see more of them now.
    pub fn tick(&mut self, player: &Player) {
        let mut missing = Vec::new();
        {
            let sender = player
                .chunk_sender
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            for chunk in self.chunks.keys() {
                if !sender.is_chunk_settled(chunk) {
                    // The client gets this chunk without the blocks, if at all.
                    if self.shown.remove(chunk) {
                        self.is_frame_shown = false;
                    }
                } else if !self.shown.contains(chunk) {
                    missing.push(*chunk);
                }
            }
        }
        if missing.is_empty() {
            return;
        }
        if !self.is_frame_shown {
            self.is_frame_shown = true;
            self.show_frame(player);
        }
        let center = player.position().to_block_pos().chunk_position();
        missing.sort_unstable_by_key(|chunk| {
            i64::from(chunk.x - center.x).pow(2) + i64::from(chunk.y - center.y).pow(2)
        });
        let mut sent = 0;
        for chunk in missing {
            sent += self.show(player, chunk);
            self.shown.insert(chunk);
            if sent >= MAX_BLOCKS {
                break;
            }
        }
    }

    /// Sends the blocks in one chunk that the world does not have. Returns how many there are.
    fn show(&self, player: &Player, chunk: Vector2<i32>) -> usize {
        let Some(loaded) = self.world.level.read_chunk_sync(&chunk, Arc::clone) else {
            return 0;
        };
        let mut sections: FxHashMap<i32, Vec<(BlockPos, BlockStateId)>> = FxHashMap::default();
        for section in self.chunks.get(&chunk).into_iter().flatten() {
            for (position, state) in self.blocks.blocks(*section) {
                let Vector3 { x, y, z } = position.0;
                if position.chunk_position() != chunk {
                    continue;
                }
                let current =
                    loaded
                        .section
                        .get_block_absolute_y((x & 15) as usize, y, (z & 15) as usize);
                if current.is_some_and(|current| current != state) {
                    sections.entry(y >> 4).or_default().push((position, state));
                }
            }
        }
        for blocks in sections.values() {
            player.try_send_client_packet(&CMultiBlockUpdate::new(blocks));
        }
        sections.values().map(Vec::len).sum()
    }

    fn show_frame(&self, player: &Player) {
        let ClientPlatform::Java(client) = player.client.as_ref() else {
            return;
        };
        self.frame.send_java_spawn_packets(client, &mut |packet| {
            client.try_enqueue_packet(packet);
        });
        let entity = self.frame.get_entity();
        if let Some(data) = entity
            .synched_data
            .get_non_default_values_for_version(&CURRENT_MC_VERSION)
        {
            let id = entity.entity_id.into();
            player.try_send_client_packet(&CSetEntityMetadata::new(id, data));
        }
    }

    /// Gives the player the blocks of the world back.
    pub fn hide(self, player: &Player) {
        if !Arc::ptr_eq(&player.world(), &self.world) {
            // The client forgot everything of the other world.
            return;
        }
        let id = VarInt(self.frame.get_entity().entity_id);
        player.try_send_client_packet(&CRemoveEntities::new(&[id]));
        let mut sender = player
            .chunk_sender
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        for chunk in &self.shown {
            if sender.is_chunk_sent(chunk) {
                sender.enqueue_chunk(*chunk);
            }
        }
    }

    /// Shows the blocks in these chunks again, because the client gets the chunks again.
    pub fn show_again(&mut self, chunks: &FxHashSet<Vector2<i32>>) {
        self.shown.retain(|chunk| !chunks.contains(chunk));
    }
}

/// An entity that is only sent to the player and never part of the world.
fn frame(world: &Arc<World>, blocks: &PlacedBlocks) -> Arc<BlockDisplayEntity> {
    let margin = Vector3::new(MARGIN, MARGIN, MARGIN);
    let size = blocks.placement.size(blocks.schematic.size).to_f64() + margin * 2.0;
    let entity = Entity::new(
        world.clone(),
        blocks.placement.origin.to_f64() - margin,
        &EntityType::BLOCK_DISPLAY,
    );
    entity.set_glowing(true);
    let frame = BlockDisplayEntity::new(entity);
    frame.init_data_tracker();
    let glass = Block::LIGHT_BLUE_STAINED_GLASS.default_state.id;
    frame.set_block_state(i32::from(glass.as_u16()));
    frame
        .display
        .set_scale(Vector3::new(size.x as f32, size.y as f32, size.z as f32));
    frame.display.set_view_range(VIEW_RANGE);
    frame
}
