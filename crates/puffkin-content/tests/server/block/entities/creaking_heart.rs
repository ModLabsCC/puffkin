use crate::test_support::{load_entities, server, world};
use puffkin_core::block::entities::BlockEntity;
use puffkin_core::block::entities::creaking_heart::{
    CreakingHeartBlockEntity, TICKS_GRACE_PERIOD, UPDATE_TICKS,
};
use puffkin_core::entity::{Entity, EntityBase};
use puffkin_core::plugin::api::events::EventPriority;
use puffkin_core::plugin::api::events::block::block_break::BlockBreakEvent;
use puffkin_core::plugin::api::events::world::generic_game::GenericGameEvent;
use puffkin_core::plugin::{BoxFuture, EventRwHandler};
use puffkin_core::server::Server;
use puffkin_core::world::World;
use puffkin_data::block_properties::{CreakingHeartLikeProperties, CreakingHeartState};
use puffkin_data::dimension::Dimension;
use puffkin_data::entity::EntityType;
use puffkin_data::{Block, BlockStateId};
use puffkin_mobs::mob::creaking::CreakingEntity;
use puffkin_nbt::compound::NbtCompound;
use puffkin_util::math::boundingbox::BoundingBox;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
use puffkin_world::chunk::ChunkData;
use puffkin_world::chunk::format::anvil::SingleChunkDataSerializer;
use puffkin_world::chunk::io::Dirtiable;
use puffkin_world::world::BlockFlags;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize};
use std::sync::{Arc, PoisonError};

#[tokio::test]
async fn heart_neighbor_tick_dirties_the_home_chunk_on_queue_and_consumption()
-> Result<(), Box<dyn std::error::Error>> {
    use puffkin_data::block_properties::{Axis, PaleOakWoodLikeProperties};

    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let pos = BlockPos::new(15, 64, 8);
    let home = ChunkData::empty_sync(0, 0);
    let east = pos.east().chunk_position();
    world
        .level
        .loaded_chunks
        .insert(pos.chunk_position(), home.clone());
    world
        .level
        .loaded_chunks
        .insert(east, ChunkData::empty_sync(1, 0));
    // Scheduled ticks only run in ticking chunks.
    world
        .forced_chunks
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(pos.chunk_position());
    world.update_active_chunks();
    load_entities(&world, pos.chunk_position());
    let state = CreakingHeartLikeProperties {
        axis: Axis::X,
        creaking_heart_state: CreakingHeartState::Uprooted,
        ..CreakingHeartLikeProperties::from_state_id(Block::CREAKING_HEART.default_state.id)
    }
    .to_state_id(&Block::CREAKING_HEART);
    let log = PaleOakWoodLikeProperties { axis: Axis::X }.to_state_id(&Block::PALE_OAK_LOG);
    world.set_block_state(&pos.west(), log, BlockFlags::empty());
    world.set_block_state(&pos, state, BlockFlags::empty());
    home.mark_dirty(false);
    assert!(!world.is_block_tick_scheduled(&pos, &Block::CREAKING_HEART));

    world.set_block_state(&pos.east(), log, BlockFlags::empty());
    assert!(world.is_block_tick_scheduled(&pos, &Block::CREAKING_HEART));
    assert!(home.is_dirty());

    // Simulate a save followed by the support chunk unloading before the check.
    home.mark_dirty(false);
    world.level.loaded_chunks.remove(&east);
    world.tick_chunks();
    world.tick_chunks();
    assert!(world.is_block_tick_scheduled(&pos, &Block::CREAKING_HEART));
    assert!(home.is_dirty());
    home.mark_dirty(false);

    // The log was removed while the chunk was away. Only the saved tick changes.
    world
        .level
        .loaded_chunks
        .insert(east, ChunkData::empty_sync(1, 0));
    for _ in 0..UPDATE_TICKS {
        world.tick_chunks();
    }
    assert_eq!(world.get_block_state_id(&pos), state);
    assert!(!world.is_block_tick_scheduled(&pos, &Block::CREAKING_HEART));
    assert!(home.is_dirty());

    // Linked hearts still receive neighbor ticks, but their own ticker checks support.
    for (creaking_heart_state, support) in [
        (CreakingHeartState::Dormant, log),
        (CreakingHeartState::Awake, Block::AIR.default_state.id),
    ] {
        let linked = CreakingHeartLikeProperties {
            creaking_heart_state,
            ..CreakingHeartLikeProperties::from_state_id(state)
        }
        .to_state_id(&Block::CREAKING_HEART);
        world.set_block_state(&pos, linked, BlockFlags::empty());
        home.mark_dirty(false);
        world.set_block_state(&pos.east(), support, BlockFlags::empty());
        assert!(world.is_block_tick_scheduled(&pos, &Block::CREAKING_HEART));
        assert!(!home.is_dirty(), "queued {creaking_heart_state:?} check");
        world.tick_chunks();
        world.tick_chunks();
        assert!(!world.is_block_tick_scheduled(&pos, &Block::CREAKING_HEART));
        assert!(!home.is_dirty(), "consumed {creaking_heart_state:?} check");
    }
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn heart_retries_when_a_required_log_chunk_is_unloaded()
-> Result<(), Box<dyn std::error::Error>> {
    use puffkin_data::block_properties::{Axis, PaleOakWoodLikeProperties};

    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let position = BlockPos::new(15, 64, 8);
    let chunk = position.chunk_position();
    world
        .level
        .loaded_chunks
        .insert(chunk, ChunkData::empty_sync(chunk.x, chunk.y));
    // Scheduled ticks only run in ticking chunks.
    world
        .forced_chunks
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(chunk);
    world.update_active_chunks();
    load_entities(&world, chunk);
    let mut props =
        CreakingHeartLikeProperties::from_state_id(Block::CREAKING_HEART.default_state.id);
    props.axis = Axis::X;
    props.creaking_heart_state = CreakingHeartState::Dormant;
    let state = props.to_state_id(&Block::CREAKING_HEART);
    let log = PaleOakWoodLikeProperties { axis: Axis::X }.to_state_id(&Block::PALE_OAK_LOG);
    world.set_block_state(&position.west(), log, BlockFlags::empty());
    world.set_block_state(&position, state, BlockFlags::empty());
    let heart = Arc::new(CreakingHeartBlockEntity::new(position));
    world.add_block_entity(heart.clone());
    heart.lock_state().ticker = -1;

    assert_eq!(world.get_block_state_id_if_loaded(&position.east()), None);
    assert_eq!(world.get_block_state_id(&position), state);
    heart.tick(&world);
    assert_eq!(world.get_block_state_id(&position), state);

    world.set_block_state(
        &position.west(),
        Block::AIR.default_state.id,
        BlockFlags::empty(),
    );
    assert_eq!(world.get_block_state_id_if_loaded(&position.east()), None);
    heart.lock_state().ticker = -1;
    heart.tick(&world);
    assert_eq!(
        CreakingHeartLikeProperties::from_state_id(world.get_block_state_id(&position))
            .creaking_heart_state,
        CreakingHeartState::Uprooted
    );

    world.set_block_state(&position.west(), log, BlockFlags::empty());
    // Drain the neighbor update before the east chunk becomes available. Like vanilla,
    // a tick scheduled between ticks runs on the next one.
    world.tick_chunks();
    assert_eq!(world.get_block_state_id_if_loaded(&position.east()), None);
    let uprooted = world.get_block_state_id(&position);
    assert_eq!(
        CreakingHeartLikeProperties::from_state_id(uprooted).creaking_heart_state,
        CreakingHeartState::Uprooted
    );

    let neighbor = position.east().chunk_position();
    let east = ChunkData::empty_sync(neighbor.x, neighbor.y);
    east.set_block_absolute_y(0, 64, 8, log);
    world.level.loaded_chunks.insert(neighbor, east);
    // The retry must run on the twentieth scheduler advance after the first check.
    for _ in 1..UPDATE_TICKS {
        world.tick_chunks();
    }
    assert_eq!(world.get_block_state_id(&position), uprooted);
    world.tick_chunks();
    assert_eq!(world.get_block_state_id(&position), state);

    world.set_block_state(
        &position.east(),
        Block::AIR.default_state.id,
        BlockFlags::empty(),
    );
    heart.lock_state().ticker = -1;
    heart.tick(&world);
    assert_eq!(
        CreakingHeartLikeProperties::from_state_id(world.get_block_state_id(&position))
            .creaking_heart_state,
        CreakingHeartState::Uprooted
    );
    world.level.shutdown().await;
    Ok(())
}

fn experience_at(world: &World, position: BlockPos) -> Result<u32, Box<dyn std::error::Error>> {
    let orbs = world.get_entities_of_type_at_box(&BoundingBox::from_block(&position), |kind| {
        kind == &EntityType::EXPERIENCE_ORB
    });
    let mut experience = 0;
    for orb in orbs {
        let orb = orb
            .cast_any()
            .downcast_ref::<puffkin_core::entity::experience_orb::ExperienceOrbEntity>()
            .ok_or("wrong experience orb type")?;
        experience += orb.experience_amount();
    }
    Ok(experience)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn creaking_heart_explosion_experience_uses_tnt_owner_and_natural_state()
-> Result<(), Box<dyn std::error::Error>> {
    use puffkin_core::entity::tnt::TNTEntity;
    use puffkin_core::world::explosion::{
        BlockInteraction, Explosion, SimpleExplosionDamageCalculator,
    };
    use puffkin_util::GameMode;

    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let position = BlockPos::new(104, 64, 104);
    let chunk = position.chunk_position();
    world
        .level
        .loaded_chunks
        .insert(chunk, ChunkData::empty_sync(chunk.x, chunk.y));
    let player = server
        .spawn_simulated_player(
            &world,
            "Notch",
            position.east().to_centered_f64(),
            GameMode::Survival,
        )
        .await?;

    // Damage credit alone must not make an unowned explosion eligible for XP.
    for (natural, owned) in [(false, true), (true, false), (true, true)] {
        let state = CreakingHeartLikeProperties {
            natural,
            ..CreakingHeartLikeProperties::from_state_id(Block::CREAKING_HEART.default_state.id)
        }
        .to_state_id(&Block::CREAKING_HEART);
        world.set_block_state(&position, state, BlockFlags::NOTIFY_ALL);
        assert!(world.get_block_entity(&position).is_some());
        if natural && owned {
            // Legacy chunks can contain just the heart state before activation.
            world.remove_block_entity(&position);
            assert!(world.get_block_entity(&position).is_none());
        }
        let owner = owned.then(|| player.player().get_entity());
        let tnt = TNTEntity::primed(&world, &position, 80, owner);
        let mut explosion =
            Explosion::new(6.0, position.to_centered_f64(), BlockInteraction::Destroy)
                .with_source(tnt.as_ref())
                .with_damage_calculator(Arc::new(SimpleExplosionDamageCalculator::new(
                    true, false, None, None,
                )));
        if !owned {
            explosion = explosion.with_indirect_source(Some(player.player().clone()));
        }
        explosion.explode(&world);
        assert_eq!(
            world.get_block_state_id(&position),
            Block::AIR.default_state.id
        );
        let experience = experience_at(&world, position)?;
        if natural && owned {
            assert!((20..=24).contains(&experience), "awarded {experience} XP");
        } else {
            assert_eq!(experience, 0, "natural={natural}, owned={owned}");
        }
    }
    server.shutdown().await;
    Ok(())
}

struct RemoveProtector {
    world: Arc<World>,
    entity_id: i32,
    event_key: &'static str,
    calls: Arc<AtomicUsize>,
}

impl EventRwHandler<GenericGameEvent> for RemoveProtector {
    fn handle<'a>(
        &'a self,
        _server: &'a Arc<Server>,
        event: &'a mut GenericGameEvent,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if event.event_key == self.event_key {
                self.calls.fetch_add(1, Relaxed);
                if let Some(protector) = self.world.get_entity_by_id(self.entity_id) {
                    self.world.remove_entity(protector.as_ref());
                }
            }
        })
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn heart_effects_stop_when_a_game_event_removes_the_protector()
-> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let position = BlockPos::new(8, 64, 8);
    let chunk_pos = position.chunk_position();
    world
        .level
        .loaded_chunks
        .insert(chunk_pos, ChunkData::empty_sync(chunk_pos.x, chunk_pos.y));
    let awake = CreakingHeartLikeProperties {
        creaking_heart_state: CreakingHeartState::Awake,
        ..CreakingHeartLikeProperties::from_state_id(Block::CREAKING_HEART.default_state.id)
    };
    for log in [position.up(), position.down()] {
        world.set_block_state(
            &log,
            Block::PALE_OAK_LOG.default_state.id,
            BlockFlags::NOTIFY_ALL,
        );
    }
    world.set_block_state(
        &position,
        awake.to_state_id(&Block::CREAKING_HEART),
        BlockFlags::NOTIFY_ALL,
    );
    let block_entity = world.get_block_entity(&position).ok_or("missing heart")?;
    let heart: &CreakingHeartBlockEntity = block_entity
        .as_any()
        .downcast_ref()
        .ok_or("wrong heart type")?;

    let create = || {
        CreakingEntity::new(Entity::new(
            world.clone(),
            Vector3::new(10.5, 64.0, 8.5),
            &EntityType::CREAKING,
        ))
    };
    let interrupted = create();
    let make_listener = |event_key, protector: &CreakingEntity| {
        let calls = Arc::new(AtomicUsize::new(0));
        server
            .plugin_manager
            .register_blocking::<GenericGameEvent, _>(
                Arc::new(RemoveProtector {
                    world: world.clone(),
                    entity_id: protector.get_entity().entity_id,
                    event_key,
                    calls: calls.clone(),
                }),
                EventPriority::Normal,
                None,
            );
        calls
    };
    let spawn_calls = make_listener("entity_place", &interrupted);
    assert!(world.spawn_entity(interrupted.clone()));
    heart.finish_spawn_protector(&world, &(interrupted.clone() as Arc<dyn EntityBase>));
    assert_eq!(spawn_calls.load(Relaxed), 1);
    assert!(interrupted.get_entity().is_removed());
    assert_eq!(interrupted.get_home_pos(), None);
    assert_eq!(heart.creaking_uuid(), None);

    let protector = create();
    assert!(world.spawn_entity(protector.clone()));
    heart.finish_spawn_protector(&world, &(protector.clone() as Arc<dyn EntityBase>));
    assert_eq!(
        heart.creaking_uuid(),
        Some(protector.get_entity().entity_uuid)
    );
    let resin_calls = make_listener("block_place", &protector);
    heart.creaking_hurt(&world, protector.as_ref());
    assert_eq!(resin_calls.load(Relaxed), 1);
    assert!(protector.get_entity().is_removed());
    server.shutdown().await;
    Ok(())
}

struct OverrideExperience {
    original: AtomicU32,
    award: AtomicU32,
    replace: AtomicBool,
}

impl EventRwHandler<BlockBreakEvent> for OverrideExperience {
    fn handle<'a>(
        &'a self,
        _server: &'a Arc<Server>,
        event: &'a mut BlockBreakEvent,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if event.block == &Block::CREAKING_HEART {
                self.original.store(event.exp, Relaxed);
                event.exp = self.award.load(Relaxed);
                if self.replace.swap(false, Relaxed) {
                    let pos = event.block_position;
                    let state = event.world.get_block_state_id(&pos);
                    event
                        .world
                        .set_block_state(&pos, BlockStateId::AIR, BlockFlags::NOTIFY_ALL);
                    event
                        .world
                        .set_block_state(&pos, state, BlockFlags::NOTIFY_ALL);
                }
            }
        })
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn heart_break_event_can_suppress_experience_without_preserving_the_protector()
-> Result<(), Box<dyn std::error::Error>> {
    use puffkin_util::GameMode;

    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let position = BlockPos::new(104, 64, 104);
    let chunk = position.chunk_position();
    world
        .level
        .loaded_chunks
        .insert(chunk, ChunkData::empty_sync(chunk.x, chunk.y));
    let state = CreakingHeartLikeProperties {
        natural: true,
        ..CreakingHeartLikeProperties::from_state_id(Block::CREAKING_HEART.default_state.id)
    }
    .to_state_id(&Block::CREAKING_HEART);
    world.set_block_state(&position, state, BlockFlags::NOTIFY_ALL);
    let player = server
        .spawn_simulated_player(
            &world,
            "Notch",
            position.east().to_centered_f64(),
            GameMode::Survival,
        )
        .await?;
    let block_entity = world.get_block_entity(&position).ok_or("missing heart")?;
    let heart: &CreakingHeartBlockEntity = block_entity
        .as_any()
        .downcast_ref()
        .ok_or("wrong heart type")?;
    let protector = CreakingEntity::new(Entity::new(
        world.clone(),
        position.south().to_centered_f64(),
        &EntityType::CREAKING,
    ));
    protector.set_transient(position);
    world.add_entity_silent(protector.clone());
    assert!(heart.try_adopt_legacy_protector(&world, protector.as_ref()));

    let listener = Arc::new(OverrideExperience {
        original: AtomicU32::new(u32::MAX),
        award: AtomicU32::new(0),
        replace: AtomicBool::new(false),
    });
    server
        .plugin_manager
        .register_blocking::<BlockBreakEvent, _>(listener.clone(), EventPriority::Normal, None);
    assert!(
        world
            .break_block(&position, Some(player.player()), BlockFlags::NOTIFY_ALL)
            .is_some()
    );
    assert!((20..=24).contains(&listener.original.load(Relaxed)));
    assert!(protector.is_tearing_down());
    assert!(
        world
            .get_entities_of_type_at_box(&BoundingBox::from_block(&position), |entity_type| {
                entity_type == &EntityType::EXPERIENCE_ORB
            })
            .is_empty()
    );
    world.set_block_state(&position, state, BlockFlags::NOTIFY_ALL);
    listener.award.store(37, Relaxed);
    assert!(
        world
            .break_block(&position, Some(player.player()), BlockFlags::NOTIFY_ALL)
            .is_some()
    );
    assert_eq!(experience_at(&world, position)?, 37);

    // A listener can install another heart with the exact same state.
    world.set_block_state(&position, state, BlockFlags::NOTIFY_ALL);
    let before = world
        .get_block_entity(&position)
        .ok_or("missing initial heart")?;
    listener.replace.store(true, Relaxed);
    assert!(
        world
            .break_block(&position, Some(player.player()), BlockFlags::NOTIFY_ALL)
            .is_none()
    );
    let replacement = world
        .get_block_entity(&position)
        .ok_or("replacement removed")?;
    assert!(!Arc::ptr_eq(&before, &replacement));
    assert_eq!(world.get_block_state_id(&position), state);
    assert!(
        world
            .break_block(&position, Some(player.player()), BlockFlags::NOTIFY_ALL)
            .is_some()
    );
    server.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn adopted_protector_is_in_the_chunk_save_until_the_link_expires()
-> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let position = BlockPos::new(0, 64, 0);
    let chunk_pos = position.chunk_position();
    let chunk = ChunkData::empty_sync(chunk_pos.x, chunk_pos.y);
    world.level.loaded_chunks.insert(chunk_pos, chunk.clone());
    world.set_block_state(
        &position,
        Block::CREAKING_HEART.default_state.id,
        BlockFlags::NOTIFY_ALL,
    );
    let heart = Arc::new(CreakingHeartBlockEntity::new(position));
    world.add_block_entity(heart.clone());
    let mut original = NbtCompound::new();
    heart.write_internal(&mut original);
    original.put_int("other_data", 42);
    world.add_block_entity_nbt(position, &original);
    let candidate = CreakingEntity::new(Entity::new(
        world.clone(),
        Vector3::new(2.5, 64.0, 0.5),
        &EntityType::CREAKING,
    ));
    candidate.set_transient(position);
    let uuid = candidate.get_entity().entity_uuid;
    assert!(heart.try_adopt_legacy_protector(&world, candidate.as_ref()));
    let saved_nbt = || -> Result<NbtCompound, Box<dyn std::error::Error>> {
        let stored = ChunkData::from_bytes(&chunk.to_pump_bytes()?, chunk_pos)?;
        let entries = stored
            .pending_block_entities
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        entries
            .get(&position)
            .cloned()
            .ok_or_else(|| "Missing saved heart".into())
    };
    assert_eq!(saved_nbt()?.get_uuid("creaking"), Some(uuid));
    heart
        .lock_state()
        .protector
        .as_mut()
        .ok_or("Missing live link")?
        .ticks_missing = TICKS_GRACE_PERIOD;
    assert!(heart.remove_protector(&world, None, None, None, false));
    let cleared = saved_nbt()?;
    assert!(cleared.get("creaking").is_none());
    assert_eq!(cleared.get_int("other_data"), Some(42));
    world.level.shutdown().await;
    Ok(())
}
