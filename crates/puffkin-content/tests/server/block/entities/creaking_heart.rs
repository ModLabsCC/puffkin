use crate::test_support::{load_entities, server, world};
use puffkin_core::block::entities::BlockEntity;
use puffkin_core::block::entities::creaking_heart::{CreakingHeartBlockEntity, UPDATE_TICKS};
use puffkin_core::entity::EntityBase;
use puffkin_core::world::World;
use puffkin_data::Block;
use puffkin_data::block_properties::{CreakingHeartLikeProperties, CreakingHeartState};
use puffkin_data::dimension::Dimension;
use puffkin_data::entity::EntityType;
use puffkin_util::math::boundingbox::BoundingBox;
use puffkin_util::math::position::BlockPos;
use puffkin_world::chunk::ChunkData;
use puffkin_world::chunk::io::Dirtiable;
use puffkin_world::world::BlockFlags;
use std::sync::Arc;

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
