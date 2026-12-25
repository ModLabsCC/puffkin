use puffkin_core::world::end::dragon_fight::{DragonFight, SAVE_FILE};
use puffkin_data::Block;
use puffkin_nbt::compound::NbtCompound;
use puffkin_nbt::tag::NbtTag;
use puffkin_util::math::position::BlockPos;
use puffkin_world::world::BlockFlags;
use puffkin_world::world_info::data_files::write_saved_data;
use uuid::Uuid;

#[tokio::test]
async fn dragon_fight_requires_a_reopened_portal_to_retire_a_dragon_without_a_gateway()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::test_support::world_in_dimension;
    use puffkin_data::dimension::Dimension;
    use puffkin_world::chunk::ChunkData;

    let folder = tempfile::tempdir()?;
    let world = world_in_dimension(&folder, Dimension::THE_END);
    let portal = BlockPos::new(8, 64, 8);
    world
        .level
        .loaded_chunks
        .insert(portal.chunk_position(), ChunkData::empty_sync(0, 0));
    let dragon = DragonFight::create_new_dragon(&world, BlockPos::new(0, 0, 0), None);
    let uuid = dragon.get_entity().entity_uuid;
    assert!(world.spawn_entity(dragon.clone()));
    let mutex = world.dragon_fight.as_ref().ok_or("missing fight")?;
    let fight = || {
        mutex
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    };
    fight().needs_state_scanning = false;
    fight().dragon_uuid = Some(uuid);
    fight().exit_portal_location = Some(portal);
    world.set_block_state(
        &portal.west(),
        Block::END_PORTAL.default_state.id,
        BlockFlags::empty(),
    );
    DragonFight::reconcile_saved_arena(mutex, &world);
    assert!(!dragon.get_entity().is_removed());
    world.set_block_state(
        &portal.west(),
        Block::AIR.default_state.id,
        BlockFlags::empty(),
    );
    DragonFight::reconcile_saved_arena(mutex, &world);
    write_saved_data(folder.path(), SAVE_FILE, fight().save())?;
    *fight() = DragonFight::load(folder.path(), 42)?;
    // A saved dragon may already be partway through its XP animation.
    let mut saved = NbtCompound::new();
    saved.put_int("DragonDeathTime", 199);
    let mob = dragon.get_mob().ok_or("missing dragon mob")?;
    mob.mob_read_nbt(&saved);
    dragon
        .get_living_entity()
        .ok_or("not living")?
        .set_health(0.0);
    mob.base_tick();
    assert!(!dragon.get_entity().is_removed());
    world.set_block_state(
        &portal.west(),
        Block::END_PORTAL.default_state.id,
        BlockFlags::empty(),
    );
    DragonFight::reconcile_saved_arena(mutex, &world);
    assert!(dragon.get_entity().is_removed());
    assert!(fight().dragon_killed);
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn dragon_fight_recovers_dying_summon_before_last_death_tick()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::test_support::world_in_dimension;
    use puffkin_data::dimension::Dimension;

    let folder = tempfile::tempdir()?;
    let world = world_in_dimension(&folder, Dimension::THE_END);
    let crystal = Uuid::new_v4();
    let mut checkpoint = NbtCompound::new();
    checkpoint.put_bool("needs_state_scanning", false);
    checkpoint.put_bool("dragon_killed", true);
    checkpoint.put_bool("previously_killed", true);
    checkpoint.put_string("respawn_stage", "summoning_dragon".into());
    checkpoint.put_list("respawn_crystals", vec![NbtTag::uuid(crystal)]);
    write_saved_data(folder.path(), SAVE_FILE, checkpoint)?;
    let mutex = world.dragon_fight.as_ref().ok_or("missing fight")?;
    let fight = || {
        mutex
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    };
    *fight() = DragonFight::load(folder.path(), 42)?;

    let dragon = DragonFight::create_new_dragon(&world, BlockPos::new(0, 0, 0), None);
    let mob = dragon.get_mob().ok_or("missing dragon mob")?;
    let mut saved = NbtCompound::new();
    saved.put_uuid("PuffkinSummoningCrystal", crystal);
    saved.put_int("DragonDeathTime", 199);
    mob.mob_read_nbt(&saved);
    assert!(world.spawn_entity(dragon.clone()));
    dragon
        .get_living_entity()
        .ok_or("not living")?
        .set_health(0.0);
    mob.base_tick();
    assert!(!dragon.get_entity().is_removed());
    DragonFight::reconcile_saved_arena(mutex, &world);
    assert_eq!(fight().dragon_uuid, Some(dragon.get_entity().entity_uuid));
    assert!(!fight().is_respawning());
    assert!(!fight().dragon_killed);
    mob.base_tick();
    assert!(fight().dragon_killed);
    assert!(dragon.get_entity().is_removed());
    world.level.shutdown().await;
    Ok(())
}
