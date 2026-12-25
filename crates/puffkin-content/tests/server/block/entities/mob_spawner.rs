use crate::test_support;
use puffkin_core::block::entities::BlockEntity;
use puffkin_core::block::entities::mob_spawner::MobSpawnerBlockEntity;
pub use puffkin_core::entity::EntityBase;
use puffkin_data::dimension::Dimension;
use puffkin_nbt::compound::NbtCompound;
use puffkin_util::GameMode;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
use puffkin_world::chunk::ChunkData;
use std::sync::atomic::Ordering;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn custom_light_limits_retry_and_apply_equipment_after_reload()
-> Result<(), Box<dyn std::error::Error>> {
    use puffkin_data::data_component_impl::EquipmentSlot;
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let pos = BlockPos::new(8, 64, 8);
    world
        .level
        .loaded_chunks
        .insert(pos.chunk_position(), ChunkData::empty_sync(0, 0));
    let _player = server
        .spawn_simulated_player(
            &world,
            "LightTester",
            Vector3::new(3.5, 64.0, 8.5),
            GameMode::Survival,
        )
        .await?;

    let mut entity = NbtCompound::new();
    entity.put_string("id", "zombie".into());
    entity.put_list("Pos", vec![10.5.into(), 64.0.into(), 8.5.into()]);
    let mut equipment = NbtCompound::new();
    equipment.put_string(
        "loot_table",
        "minecraft:equipment/trial_chamber_melee".into(),
    );
    equipment.put_float("slot_drop_chances", 0.25);
    let mut data = NbtCompound::new();
    data.put_compound("entity", entity);
    data.put_compound("equipment", equipment);
    let mut tag = NbtCompound::new();
    tag.put_short("Delay", 0);
    tag.put_short("SpawnCount", 1);
    for limit in [15, 0] {
        let mut rules = NbtCompound::new();
        rules.put_int("block_light_limit", limit);
        data.put_compound("custom_spawn_rules", rules);
        tag.put_compound("SpawnData", data.clone());
        let mut saved = NbtCompound::new();
        MobSpawnerBlockEntity::from_nbt(&tag, pos).write_nbt(&mut saved);
        let spawner = MobSpawnerBlockEntity::from_nbt(&saved, pos);
        spawner.tick(&world);
        let delay = spawner.delay.load(Ordering::Relaxed);
        if limit == 15 {
            assert_eq!(delay, 0);
            assert!(world.entities.load().is_empty());
        } else {
            assert!((200..800).contains(&delay));
            let entities = world.entities.load_full();
            let mob = entities
                .iter()
                .find_map(|entity| entity.get_mob())
                .ok_or("missing zombie")?;
            assert_eq!(
                mob.get_mob_entity()
                    .drop_chance(&EquipmentSlot::MAIN_HAND)
                    .to_bits(),
                0.25f32.to_bits()
            );
        }
    }
    server.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn configured_slime_keeps_its_size_after_reload() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let pos = BlockPos::new(8, 64, 8);
    world
        .level
        .loaded_chunks
        .insert(pos.chunk_position(), ChunkData::empty_sync(0, 0));
    let _player = server
        .spawn_simulated_player(
            &world,
            "SpawnerTest",
            Vector3::new(3.5, 64.0, 8.5),
            GameMode::Survival,
        )
        .await?;

    let mut entity = NbtCompound::new();
    entity.put_string("id", "minecraft:slime".to_string());
    entity.put_int("Size", 2);
    entity.put_list("Pos", vec![10.5.into(), 64.0.into(), 8.5.into()]);
    let mut data = NbtCompound::new();
    data.put_compound("entity", entity);
    let mut tag = NbtCompound::new();
    tag.put_compound("SpawnData", data);
    tag.put_short("Delay", 0);
    tag.put_short("SpawnCount", 1);
    let mut saved = NbtCompound::new();
    MobSpawnerBlockEntity::from_nbt(&tag, pos).write_nbt(&mut saved);
    MobSpawnerBlockEntity::from_nbt(&saved, pos).tick(&world);

    let entities = world.entities.load_full();
    let slime = entities
        .iter()
        .find_map(|entity| entity.get_mob()?.as_cube_mob())
        .ok_or("No slime spawned")?;
    assert_eq!(slime.get_size(), 3);
    assert_eq!(slime.get_entity().pos.load(), Vector3::new(10.5, 64.0, 8.5));
    server.shutdown().await;
    Ok(())
}
