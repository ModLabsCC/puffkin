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

/// Chunks look for places at the same time, so each has to look at the cap again when its turn
/// comes.
#[tokio::test]
async fn parallel_spawns_stop_at_the_mob_cap() -> Result<(), Box<dyn std::error::Error>> {
    use crate::test_support::{java_sound_recipient, server};
    use puffkin_data::{Block, dimension::Dimension, entity::MobCategory};
    use puffkin_world::chunk::{ChunkData, palette::BiomePalette};

    const RADIUS: i32 = 9;
    const FLOOR: i32 = -63;
    /// The largest of the biome. A group that starts below the cap can end above it.
    const GROUP_SIZE: usize = 4;
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let (player, _peer) = java_sound_recipient(&server, &world, "Spawner")?;
    let pos = Vector3::new(8.5, f64::from(FLOOR) + 40.0, 8.5);
    player.get_entity().set_pos(pos);
    let chunks = (-RADIUS..=RADIUS).flat_map(|x| (-RADIUS..=RADIUS).map(move |z| (x, z)));
    for (x, z) in chunks.clone() {
        let chunk = ChunkData::empty_sync(x, z);
        chunk
            .section
            .biome_sections
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            // Most of its mobs don't care about light.
            .fill(BiomePalette::Homogeneous(Biome::NETHER_WASTES.id));
        for column in 0..256 {
            let stone = Block::STONE.default_state.id;
            chunk.set_block_absolute_y(column % 16, FLOOR, column / 16, stone);
        }
        world.level.loaded_chunks.insert(Vector2::new(x, z), chunk);
    }
    *world.active_chunks.write().map_err(|_| "active chunks")? =
        Arc::new(chunks.map(|(x, z)| Vector2::new(x, z)).collect());
    // So many chunks that only the cap of the player counts.
    let state = SpawnState::new(i32::from(u16::MAX), &world.entities, &world);
    world.spawn_state.store(Arc::new(state));

    for _ in 0..200 {
        world.tick_chunks();
    }
    let entities = world.entities.load();
    let is_monster = |entity: &&Arc<dyn EntityBase>| {
        entity.get_entity().entity_type.category == &MobCategory::MONSTER
    };
    let monsters = entities.iter().filter(is_monster).count();
    let cap = MobCategory::MONSTER.max as usize;
    assert!((cap..cap + GROUP_SIZE).contains(&monsters), "{monsters}");
    world.level.shutdown().await;
    Ok(())
}
