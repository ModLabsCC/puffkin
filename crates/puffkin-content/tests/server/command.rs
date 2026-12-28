use crate::test_support;
use puffkin_blocks::command::CommandBlock;
use puffkin_core::block::entities::command_block::CommandBlockEntity;
use puffkin_core::entity::{Entity, EntityBase};
use puffkin_data::dimension::Dimension;
use puffkin_data::entity::EntityType;
use puffkin_mobs::passive::cow::CowEntity;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
use puffkin_world::chunk::ChunkData;
use std::sync::Arc;
use std::sync::atomic::Ordering;

/// Every way to take over a rotation has to keep the pitch and the yaw apart.
#[tokio::test]
async fn local_coordinates_follow_the_rotation_of_the_source()
-> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let start = Vector3::new(8.5, 64.0, 8.5);
    let chunk = BlockPos::floored_v(start).chunk_position();
    world
        .level
        .loaded_chunks
        .insert(chunk, ChunkData::empty_sync(chunk.x, chunk.y));
    let cow = CowEntity::new(Entity::new(world.clone(), start, &EntityType::COW));
    world.add_entity_silent(cow.clone());
    let entity = cow.get_entity();
    let block = Arc::new(CommandBlockEntity::new(
        BlockPos::new(0, 64, 0),
        true,
        false,
    ));
    block.update_last_execution.store(false, Ordering::Relaxed);

    let cow_id = entity.entity_uuid;
    for source in [
        "at @s".to_owned(),
        "positioned as @s rotated as @s".to_owned(),
        "positioned as @s facing 0.5 64 8.5".to_owned(),
    ] {
        entity.set_pos(start);
        // West
        entity.set_rotation(90.0, 0.0);
        let command = format!("execute as {cow_id} {source} run tp @s ^ ^ ^2");
        assert!(CommandBlock::perform_command(
            &server, &world, &block, &command
        ));
        let moved = entity.pos.load() - start;
        assert!(
            (moved - Vector3::new(-2.0, 0.0, 0.0)).length() < 1.0e-6,
            "{source}: {moved:?}"
        );
    }
    Ok(())
}

/// Vanilla's `TeleportCommand.performTeleport` ends the fall of what it moved.
#[tokio::test]
async fn teleported_entities_stop_falling() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let start = Vector3::new(8.5, 64.0, 8.5);
    let chunk = BlockPos::floored_v(start).chunk_position();
    world
        .level
        .loaded_chunks
        .insert(chunk, ChunkData::empty_sync(chunk.x, chunk.y));
    let cow = CowEntity::new(Entity::new(world.clone(), start, &EntityType::COW));
    world.add_entity_silent(cow.clone());
    let entity = cow.get_entity();
    entity.velocity.store(Vector3::new(0.5, -1.0, 0.25));
    entity.on_ground.store(false, Ordering::Relaxed);
    let block = Arc::new(CommandBlockEntity::new(
        BlockPos::new(0, 64, 0),
        true,
        false,
    ));
    block.update_last_execution.store(false, Ordering::Relaxed);

    let command = format!("tp {} 8.5 70 8.5", entity.entity_uuid);
    assert!(CommandBlock::perform_command(
        &server, &world, &block, &command
    ));
    assert_eq!(entity.velocity.load(), Vector3::new(0.5, 0.0, 0.25));
    assert!(entity.on_ground.load(Ordering::Relaxed));
    Ok(())
}
