use crate::test_support::world;
use puffkin_core::entity::mob::shulker::ShulkerEntity;
use puffkin_core::entity::{Entity, EntityBase};
use puffkin_core::world::{BlockFlags, World};
use puffkin_data::Block;
use puffkin_data::entity::EntityType;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector2::Vector2;
use puffkin_util::math::vector3::Vector3;
use puffkin_world::chunk::ChunkData;
use std::sync::Arc;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn spawn(world: &Arc<World>) -> Arc<ShulkerEntity> {
    let shulker = ShulkerEntity::new(Entity::new(
        world.clone(),
        Vector3::new(0.5, 64.0, 0.5),
        &EntityType::SHULKER,
    ));
    world.spawn_entity(shulker.clone());
    shulker
}

#[tokio::test]
async fn opening_shulker_box_teleports_a_shulker_in_the_lids_path() -> TestResult {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    for chunk in [Vector2::new(0, 0), Vector2::new(0, -1)] {
        world
            .level
            .loaded_chunks
            .insert(chunk, ChunkData::empty_sync(0, 0));
    }
    *world.active_chunks.write().map_err(|_| "active chunks")? = Arc::new(
        [Vector2::new(0, 0), Vector2::new(0, -1)]
            .into_iter()
            .collect(),
    );
    let flags = BlockFlags::SKIP_BLOCK_ADDED_CALLBACK | BlockFlags::UPDATE_KNOWN_SHAPE;
    let lid = BlockPos::new(0, 63, 0);
    world.set_block_state(&lid, Block::SHULKER_BOX.default_state.id, flags);
    let box_entity = world.get_block_entity(&lid).ok_or("missing shulker box")?;
    world.set_block_state(
        &BlockPos::new(1, 66, -8),
        Block::STONE.default_state.id,
        flags,
    );
    let inventory = box_entity
        .clone()
        .get_inventory()
        .ok_or("missing inventory")?;
    inventory.on_open();
    inventory.on_open();
    box_entity.tick(&world);
    world.flush_synced_block_events();
    let shulker = spawn(&world);
    shulker.get_entity().random.set_seed(42);
    box_entity.tick(&world);
    assert_eq!(
        shulker.get_entity().block_pos.load(),
        BlockPos::new(1, 67, -8)
    );
    world.level.shutdown().await;
    Ok(())
}
