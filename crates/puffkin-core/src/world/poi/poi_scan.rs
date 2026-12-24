use std::sync::Arc;
use std::sync::atomic::Ordering;

use puffkin_data::block_properties::WhiteBedLikeProperties as BedProperties;
use puffkin_data::poi_type::PoiType;
use puffkin_data::tag::{Block as BlockTag, Taggable};
use puffkin_util::math::boundingbox::BoundingBox;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
use puffkin_world::chunk::ChunkData;
use puffkin_world::chunk::palette::BlockPalette;
use puffkin_world::poi::{PoiStorage, SectionPos};

use crate::block::blocks::bed::BedBlock;
use crate::entity::passive::villager::VillagerEntity;
use crate::world::World;

pub(crate) const MAX_CHUNKS_PER_TICK: usize = 8;

fn collect_section_palette(
    palette: &BlockPalette,
    chunk_x: i32,
    section_y: i32,
    chunk_z: i32,
) -> Vec<(BlockPos, PoiType)> {
    if !palette.contains_matching(|state| PoiType::from_state_id(state.as_u16()).is_some()) {
        return Vec::new();
    }
    let mut found = Vec::new();
    for y in 0..BlockPalette::SIZE {
        for z in 0..BlockPalette::SIZE {
            for x in 0..BlockPalette::SIZE {
                let state = palette.get(x, y, z);
                if let Some(poi_type) = PoiType::from_state_id(state.as_u16()) {
                    found.push((
                        BlockPos(Vector3::new(
                            chunk_x * BlockPalette::SIZE as i32 + x as i32,
                            section_y * BlockPalette::SIZE as i32 + y as i32,
                            chunk_z * BlockPalette::SIZE as i32 + z as i32,
                        )),
                        poi_type,
                    ));
                }
            }
        }
    }
    found
}

/// Refreshes the chunk's points of interest and returns its occupied bed heads.
pub(crate) fn scan_chunk(storage: &mut PoiStorage, chunk: &ChunkData) -> Vec<BlockPos> {
    let mut occupied_beds = Vec::new();
    let mut sections = Vec::new();
    {
        let palettes = chunk
            .section
            .block_sections
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let base_y = chunk.section.min_y / 16;
        for (index, palette) in palettes.iter().enumerate() {
            let section_y = base_y + index as i32;
            let found = collect_section_palette(palette, chunk.x, section_y, chunk.z);
            occupied_beds.extend(found.iter().filter_map(|&(pos, poi_type)| {
                (poi_type == PoiType::Home && is_occupied_bed(palette, pos)).then_some(pos)
            }));
            sections.push((SectionPos::new(chunk.x, section_y, chunk.z), found));
        }
    }
    for (section, found) in sections {
        storage.refresh_section(section, &found);
    }
    occupied_beds
}

fn is_occupied_bed(palette: &BlockPalette, pos: BlockPos) -> bool {
    let relative = |coordinate: i32| coordinate.rem_euclid(BlockPalette::SIZE as i32) as usize;
    let state = palette.get(relative(pos.0.x), relative(pos.0.y), relative(pos.0.z));
    BedProperties::from_state_id(state).occupied
}

impl World {
    /// Frees beds that were saved as occupied without the villager sleeping in them. Worlds saved
    /// before villagers kept `sleeping_pos` have such beds, and no villager claims them again.
    pub(crate) fn free_abandoned_beds(self: &Arc<Self>) {
        let mut unchecked_beds = self
            .unchecked_beds
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if unchecked_beds.is_empty() {
            return;
        }
        let mut abandoned = Vec::new();
        unchecked_beds.retain(|&bed_pos| {
            let chunk_pos = bed_pos.chunk_position();
            if !self.level.is_chunk_loaded(&chunk_pos) {
                return false;
            }
            let entities_live = self
                .level
                .read_entity_chunk_sync(&chunk_pos, |chunk| chunk.live.load(Ordering::Acquire));
            if entities_live != Some(true) {
                return true;
            }
            if !self.has_sleeper(bed_pos) {
                abandoned.push(bed_pos);
            }
            false
        });
        drop(unchecked_beds);
        for bed_pos in abandoned {
            let (block, state) = self.get_block_and_state(&bed_pos);
            if block.has_tag(&BlockTag::MINECRAFT_BEDS) {
                BedBlock::set_occupied(false, self, block, &bed_pos, state.id);
            }
        }
    }

    fn has_sleeper(&self, bed_pos: BlockPos) -> bool {
        self.players
            .load()
            .iter()
            .any(|player| player.sleeping_bed_pos.load() == Some(bed_pos))
            || self
                .get_entities_at_box(&BoundingBox::from_block(&bed_pos))
                .iter()
                .filter_map(|entity| entity.cast_any().downcast_ref::<VillagerEntity>())
                .any(|villager| villager.is_sleeping_at(bed_pos))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::Entity;
    use crate::entity::ai::test_support::{load_entities, server};
    use puffkin_data::Block;
    use puffkin_data::dimension::Dimension;
    use puffkin_data::entity::EntityType;
    use puffkin_util::math::vector2::Vector2;
    use puffkin_world::world::BlockFlags;

    #[test]
    fn scan_section_finds_poi_blocks() {
        let dir = std::env::temp_dir().join("puffkin_poi_scan_test");
        let _ = std::fs::remove_dir_all(&dir);

        let bed_state = Block::WHITE_BED
            .states
            .iter()
            .find(|state| PoiType::from_state_id(state.id.as_u16()) == Some(PoiType::Home));
        assert!(bed_state.is_some());
        let Some(bed_state) = bed_state else {
            return;
        };
        let bell_state = Block::BELL.default_state;

        let mut palette = BlockPalette::default();
        palette.set(1, 2, 3, bed_state.id);
        palette.set(4, 5, 6, bell_state.id);

        let found = collect_section_palette(&palette, 0, 0, 0);
        let bed_pos = BlockPos(Vector3::new(1, 2, 3));
        let bell_pos = BlockPos(Vector3::new(4, 5, 6));
        assert_eq!(found.len(), 2);
        assert!(found.contains(&(bed_pos, PoiType::Home)));
        assert!(found.contains(&(bell_pos, PoiType::Meeting)));

        let mut storage = PoiStorage::new(dir);
        storage.refresh_section(SectionPos::new(0, 0, 0), &found);
        assert_eq!(storage.get_type(&bed_pos), Some(PoiType::Home));
        assert_eq!(storage.get_type(&bell_pos), Some(PoiType::Meeting));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn only_beds_without_a_sleeper_are_freed() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let chunk_pos = Vector2::new(0, 0);
        world
            .level
            .loaded_chunks
            .insert(chunk_pos, ChunkData::empty_sync(0, 0));
        load_entities(&world, chunk_pos);

        let (slept_in, abandoned) = (BlockPos::new(4, 64, 4), BlockPos::new(12, 64, 12));
        let mut props = BedProperties::default(&Block::WHITE_BED);
        props.occupied = true;
        for bed in [slept_in, abandoned] {
            world.set_block_state(
                &bed,
                props.to_state_id(&Block::WHITE_BED),
                BlockFlags::empty(),
            );
        }
        let villager = VillagerEntity::new(Entity::new(
            world.clone(),
            slept_in.to_f64(),
            &EntityType::VILLAGER,
        ));
        assert!(villager.start_sleeping(slept_in));
        world.spawn_entity_non_save(villager);

        world
            .unchecked_beds
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .extend([slept_in, abandoned]);
        world.free_abandoned_beds();

        let occupied = |bed| BedProperties::from_state_id(world.get_block_state(&bed).id).occupied;
        assert!(occupied(slept_in));
        assert!(!occupied(abandoned));
        server.shutdown().await;
        Ok(())
    }
}
