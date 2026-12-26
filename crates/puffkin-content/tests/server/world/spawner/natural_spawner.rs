use puffkin_core::entity::EntityBase;
use puffkin_core::entity::mob::spawn::{EntitySpawnReason, finalize_spawn};
use puffkin_core::entity::r#type::from_type;
use puffkin_core::world::entity_list::EntityList;
use puffkin_core::world::spawner::natural_spawner::SpawnState;
use puffkin_data::chunk::Biome;
use puffkin_data::entity::EntityType;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector2::Vector2;
use puffkin_util::math::vector3::Vector3;
use std::sync::Arc;
use uuid::Uuid;

#[tokio::test]
async fn wolf_pack_keeps_the_variant_of_its_first_biome() -> Result<(), Box<dyn std::error::Error>>
{
    use crate::test_support::world;
    use puffkin_core::entity::mob::spawn::SpawnGroupData;
    use puffkin_data::wolf_variant::WolfVariant;
    use puffkin_world::chunk::{ChunkData, palette::BiomePalette};

    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let mut group = None;
    for (chunk_x, biome) in [(0, Biome::GROVE), (1, Biome::FOREST)] {
        let chunk = ChunkData::empty_sync(chunk_x, 0);
        chunk
            .section
            .biome_sections
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .fill(BiomePalette::Homogeneous(biome.id));
        let chunk_pos = Vector2::new(chunk_x, 0);
        world.level.loaded_chunks.insert(chunk_pos, chunk);
        let wolf = from_type(
            &EntityType::WOLF,
            Vector3::new(f64::from(chunk_x * 16 + 8), 64.0, 8.0),
            &world,
            Uuid::new_v4(),
        );
        group = finalize_spawn(&wolf, &world, EntitySpawnReason::ChunkGeneration, group);
        assert!(matches!(
            group,
            Some(SpawnGroupData::WolfPack(WolfVariant::Snowy))
        ));
    }
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn stationary_mob_uses_spawn_cost_from_newly_loaded_neighbor()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::test_support::world;
    use puffkin_core::entity::r#type::from_type;
    use puffkin_world::chunk::ChunkData;

    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    world
        .level
        .loaded_chunks
        .insert(Vector2::new(0, 0), ChunkData::empty_sync(0, 0));
    let pos = BlockPos::new(0, 64, 5);
    let mob: Arc<dyn EntityBase> = from_type(
        &EntityType::ENDERMAN,
        Vector3::new(0.5, 64.0, 5.5),
        &world,
        Uuid::new_v4(),
    );
    let entities = EntityList::default();
    entities.store(Arc::new(vec![mob]));
    // Vanilla 26.4 BiomeManager with seed 0 selects quart (-1, 16, 0).
    let chunk = ChunkData::empty_sync(-1, 0);
    chunk
        .section
        .biome_sections
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner)[8]
        .set(3, 0, 0, Biome::WARPED_FOREST.id);
    world.level.loaded_chunks.insert(Vector2::new(-1, 0), chunk);
    let state = SpawnState::new(289, &entities, &world);
    assert!(!state.can_spawn(&EntityType::ENDERMAN, &pos, &world));
    world.level.shutdown().await;
    Ok(())
}
