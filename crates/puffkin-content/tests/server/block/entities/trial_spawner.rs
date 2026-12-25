use crate::test_support;
use puffkin_core::block::entities::BlockEntity;
pub use puffkin_core::block::entities::trial_spawner::{
    PlayerDetector, TrialSpawner, TrialSpawnerBlockEntity, TrialSpawnerFullConfig,
};
use puffkin_core::entity::mob::{Mob, MobEntity};
use puffkin_core::entity::{Entity, EntityBase};
use puffkin_core::world::World;
use puffkin_core::world::game_event::{GameEventContext, GameEventListener};
use puffkin_data::Block;
use puffkin_data::block_properties::TrialSpawnerState;
use puffkin_data::dimension::Dimension;
use puffkin_data::entity::EntityType;
use puffkin_data::game_event::GameEvent;
use puffkin_data::trial_spawner::TrialSpawnerKey;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
use puffkin_world::chunk::ChunkData;
use puffkin_world::world::BlockFlags;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, OnceLock};
use uuid::Uuid;

struct SpawnEvents {
    listener: MobEntity,
    spawner: Arc<TrialSpawnerBlockEntity>,
    placements: Mutex<Vec<(Vector3<f64>, Option<Uuid>)>>,
}

impl Mob for SpawnEvents {
    fn get_mob_entity(&self) -> &MobEntity {
        &self.listener
    }

    fn for_each_game_event_listener(&self, visit: &mut dyn FnMut(&dyn GameEventListener)) {
        visit(self);
    }
}

impl GameEventListener for SpawnEvents {
    fn listener_position(&self) -> Vector3<f64> {
        self.get_entity().pos.load()
    }

    fn listener_radius(&self) -> i32 {
        GameEvent::EntityPlace.notification_radius()
    }

    fn handle_game_event(
        &self,
        _world: &World,
        event: GameEvent,
        context: &GameEventContext<'_>,
        position: Vector3<f64>,
    ) -> bool {
        if event != GameEvent::EntityPlace {
            return false;
        }
        let source = context
            .source_entity
            .map(|entity| entity.get_entity().entity_uuid);
        // World::post_game_event calls listeners inline during the block entity tick.
        let recorded_spawn = self
            .spawner
            .trial_spawner
            .try_lock()
            .ok()
            .and_then(|spawner| spawner.data.current_mobs.iter().next().copied());
        assert_eq!(source, recorded_spawn);
        self.placements
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push((position, source));
        true
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn flooded_trial_spawner_counts_only_the_spawn_after_draining()
-> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let pos = BlockPos::new(8, 64, 8);
    let below = BlockPos::new(8, 63, 8);
    let above = BlockPos::new(8, 65, 8);
    world
        .level
        .loaded_chunks
        .insert(pos.chunk_position(), ChunkData::empty_sync(0, 0));
    world.set_block_state(&below, Block::STONE.default_state.id, BlockFlags::empty());
    world.set_block_state(
        &pos,
        Block::TRIAL_SPAWNER.default_state.id,
        BlockFlags::empty(),
    );
    world.set_block_state(&above, Block::WATER.default_state.id, BlockFlags::empty());

    let mut config = TrialSpawnerFullConfig::from_key(&TrialSpawnerKey::Breeze);
    config.normal.spawn_range = 0;
    let mut trial = TrialSpawner::new(config, PlayerDetector::default());
    trial.data.registered_players.insert(Uuid::new_v4());
    trial.set_state(&world, pos, TrialSpawnerState::Active);
    let spawner = Arc::new(TrialSpawnerBlockEntity {
        position: pos,
        world: OnceLock::new(),
        dirty: AtomicBool::new(false),
        trial_spawner: Mutex::new(trial),
    });
    world.add_block_entity(spawner.clone());
    let events = Arc::new(SpawnEvents {
        listener: MobEntity::new(Entity::new(
            world.clone(),
            Vector3::new(12.5, 65.0, 8.5),
            &EntityType::ZOMBIE,
        )),
        spawner: spawner.clone(),
        placements: Mutex::new(Vec::new()),
    });
    assert!(world.add_entity_silent(events.clone()));

    let spawn_count = || {
        spawner
            .trial_spawner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .data
            .total_mobs_spawned
    };
    for _ in 0..64 {
        spawner.tick(&world);
    }
    assert_eq!(spawn_count(), 0);
    assert!(
        events
            .placements
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_empty()
    );

    world.set_block_state(&above, Block::AIR.default_state.id, BlockFlags::empty());
    for _ in 0..64 {
        spawner.tick(&world);
        if spawn_count() > 0 {
            break;
        }
    }
    assert_eq!(spawn_count(), 1);
    let placements = std::mem::take(
        &mut *events
            .placements
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
    );
    let [(position, Some(uuid))] = placements.as_slice() else {
        return Err("Expected one entity placement event after releasing the spawner lock".into());
    };
    let breeze = world
        .get_entity_by_uuid(*uuid)
        .ok_or("Missing spawned Breeze")?;
    assert_eq!(breeze.get_entity().entity_type, &EntityType::BREEZE);
    assert_eq!(*position, above.to_centered_f64());

    server.shutdown().await;
    Ok(())
}
