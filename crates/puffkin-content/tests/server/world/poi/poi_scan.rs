use crate::test_support::{load_entities, server};
use puffkin_core::entity::Entity;
use puffkin_data::Block;
use puffkin_data::block_properties::WhiteBedLikeProperties as BedProperties;
use puffkin_data::dimension::Dimension;
use puffkin_data::entity::EntityType;
use puffkin_mobs::passive::villager::VillagerEntity;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector2::Vector2;
use puffkin_world::chunk::ChunkData;
use puffkin_world::world::BlockFlags;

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
