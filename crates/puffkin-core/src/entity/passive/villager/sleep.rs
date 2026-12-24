use puffkin_data::Block;
use puffkin_data::entity::EntityPose;
use puffkin_data::tag::{Block as BlockTag, Taggable};
use puffkin_data::tracked_data;
use puffkin_nbt::compound::NbtCompound;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;

use crate::block::blocks::bed::BedBlock;
use crate::entity::EntityBase;
use crate::entity::ai::brain::memory::codec::{block_pos_from_tag, block_pos_to_tag};
use crate::entity::ai::brain::memory::types;

use super::VillagerEntity;

const ADJUST_HEIGHT: f64 = 0.125;
const SLEEPING_POS_TAG: &str = "sleeping_pos";

impl VillagerEntity {
    #[must_use]
    pub fn is_sleeping(&self) -> bool {
        self.sleeping_pos
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_some()
    }

    pub fn start_sleeping(&self, bed_pos: BlockPos) -> bool {
        let world = self.get_entity().world.load();
        let (block, state) = world.get_block_and_state(&bed_pos);
        if !block.has_tag(&BlockTag::MINECRAFT_BEDS) {
            return false;
        }
        let Some(height) = BedBlock::get_sleep_height(state) else {
            return false;
        };

        self.get_entity()
            .set_pos(bed_pos.to_f64().add_raw(0.0, height + ADJUST_HEIGHT, 0.0));
        BedBlock::set_occupied(true, &world, block, &bed_pos, state.id);
        self.get_entity().set_pose(EntityPose::Sleeping);
        self.get_entity()
            .set_synced_data(tracked_data::villager::SLEEPING_POS_ID, Some(bed_pos));
        self.get_entity().set_velocity(Vector3::default());
        *self
            .sleeping_pos
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(bed_pos);
        true
    }

    pub(super) fn write_sleeping_pos(&self, nbt: &mut NbtCompound) {
        let sleeping_pos = *self
            .sleeping_pos
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(bed_pos) = sleeping_pos {
            nbt.put(SLEEPING_POS_TAG, block_pos_to_tag(bed_pos));
        }
    }

    pub(super) fn read_sleeping_pos(&self, nbt: &NbtCompound) {
        let sleeping_pos = nbt.get(SLEEPING_POS_TAG).and_then(block_pos_from_tag);
        *self
            .sleeping_pos
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = sleeping_pos;
        self.get_entity()
            .set_synced_data(tracked_data::villager::SLEEPING_POS_ID, sleeping_pos);
        if sleeping_pos.is_some() {
            self.get_entity().set_pose(EntityPose::Sleeping);
        }
    }

    pub fn stop_sleeping(&self) {
        let world = self.get_entity().world.load();
        let bed_pos = self
            .sleeping_pos
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(bed_pos) = bed_pos
            && let Some(state_id) = world.get_block_state_id_if_loaded(&bed_pos)
        {
            let block = Block::from_state_id(state_id);
            if block.has_tag(&BlockTag::MINECRAFT_BEDS) {
                BedBlock::set_occupied(false, &world, block, &bed_pos, state_id);

                BedBlock::stand_up(self.get_entity(), &world, &bed_pos, state_id);
            }
        }

        let position = self.get_entity().pos.load();
        self.get_entity().set_pose(EntityPose::Standing);
        self.get_entity().set_pos(position);
        self.get_entity()
            .set_synced_data(tracked_data::villager::SLEEPING_POS_ID, None::<BlockPos>);
    }

    pub fn wake_up(&self) {
        self.stop_sleeping();
        let time = self
            .get_entity()
            .world
            .load()
            .level_time
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .world_age;
        self.mob_entity
            .with_brain(self, |brain| brain.set(types::LAST_WOKEN, time));
    }

    #[must_use]
    pub fn is_sleeping_at(&self, bed_pos: BlockPos) -> bool {
        *self
            .sleeping_pos
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            == Some(bed_pos)
    }

    #[must_use]
    pub fn check_bed_exists(&self) -> bool {
        if !self.is_sleeping() {
            return false;
        }
        let Some(bed_pos) = *self
            .sleeping_pos
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
        else {
            return false;
        };
        let world = self.get_entity().world.load();
        let (block, state) = world.get_block_and_state(&bed_pos);
        block.has_tag(&BlockTag::MINECRAFT_BEDS) && BedBlock::get_sleep_height(state).is_some()
    }
}

#[cfg(test)]
mod tests {
    use puffkin_data::dimension::Dimension;
    use puffkin_data::entity::EntityType;
    use puffkin_util::math::vector2::Vector2;
    use puffkin_world::{chunk::ChunkData, world::BlockFlags};

    use super::*;
    use crate::entity::Entity;
    use crate::entity::ai::test_support::server;
    use crate::entity::r#type::load_entity_from_nbt;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn sleep_survives_saving() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        world
            .level
            .loaded_chunks
            .insert(Vector2::new(0, 0), ChunkData::empty_sync(0, 0));
        let bed = BlockPos::new(8, 64, 8);
        world.set_block_state(&bed, Block::WHITE_BED.default_state.id, BlockFlags::empty());
        let villager = VillagerEntity::new(Entity::new(
            world.clone(),
            bed.to_f64(),
            &EntityType::VILLAGER,
        ));
        assert!(villager.start_sleeping(bed));

        let mut nbt = NbtCompound::new();
        villager.write_nbt(&mut nbt);
        let loaded = load_entity_from_nbt(&nbt, Vector3::default(), &world).ok_or("not loaded")?;
        let loaded = loaded
            .cast_any()
            .downcast_ref::<VillagerEntity>()
            .ok_or("not a villager")?;

        assert!(loaded.is_sleeping_at(bed));
        assert_eq!(loaded.get_entity().pose.load(), EntityPose::Sleeping);
        server.shutdown().await;
        Ok(())
    }
}
