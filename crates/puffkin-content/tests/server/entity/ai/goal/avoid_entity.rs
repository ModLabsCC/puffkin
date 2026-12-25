use crate::test_support::world;
use puffkin_core::entity::ai::goal::avoid_entity::AvoidEntityGoal;
use puffkin_core::entity::mob::Mob;
use puffkin_core::entity::{Entity, EntityBase};
use puffkin_data::Block;
use puffkin_data::entity::EntityType;
use puffkin_mobs::mob::creeper::CreeperEntity;
use puffkin_mobs::mob::skeleton::SkeletonEntityBase;
use puffkin_mobs::mob::spider::SpiderEntity;
use puffkin_mobs::passive::wolf::WolfEntity;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector2::Vector2;
use puffkin_util::math::vector3::Vector3;
use puffkin_world::chunk::ChunkData;
use puffkin_world::world::BlockFlags;
use std::sync::atomic::Ordering;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn stone_floor(world: &std::sync::Arc<puffkin_core::world::World>) {
    for chunk_x in -2..=1 {
        for chunk_z in -2..=1 {
            world.level.loaded_chunks.insert(
                Vector2::new(chunk_x, chunk_z),
                ChunkData::empty_sync(chunk_x, chunk_z),
            );
        }
    }
    let flags = BlockFlags::SKIP_BLOCK_ADDED_CALLBACK | BlockFlags::UPDATE_KNOWN_SHAPE;
    for x in -20..=20 {
        for z in -20..=20 {
            world.set_block_state(
                &BlockPos::new(x, 63, z),
                Block::STONE.default_state.id,
                flags,
            );
        }
    }
}

#[tokio::test]
async fn creepers_flee_ocelots_and_cats() -> TestResult {
    for threat_type in [&EntityType::OCELOT, &EntityType::CAT] {
        let folder = tempfile::tempdir()?;
        let world = world(&folder);
        stone_floor(&world);

        let creeper = CreeperEntity::new(Entity::new(
            world.clone(),
            Vector3::new(0.5, 64.0, 0.5),
            &EntityType::CREEPER,
        ));
        let threat = puffkin_core::entity::r#type::from_type(
            threat_type,
            Vector3::new(2.5, 64.0, 0.5),
            &world,
            uuid::Uuid::new_v4(),
        );
        for entity in [creeper.get_entity(), threat.get_entity()] {
            entity.on_ground.store(true, Ordering::Relaxed);
        }
        world.spawn_entity(creeper.clone());
        world.spawn_entity(threat);

        let fled = (1..=40).any(|tick| {
            creeper
                .get_entity()
                .tick_count
                .store(tick, Ordering::Relaxed);
            creeper.mob_entity.server_ai_step(&*creeper, &*creeper);
            creeper
                .mob_entity
                .goals_selector
                .is_running::<AvoidEntityGoal>()
        });
        world.level.shutdown().await;

        assert!(fled, "the creeper did not flee");
    }
    Ok(())
}

#[tokio::test]
async fn jockey_skeleton_flees_a_wolf_on_its_spider() -> TestResult {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    stone_floor(&world);

    let pos = Vector3::new(0.5, 64.0, 0.5);
    let spider = SpiderEntity::new(Entity::new(world.clone(), pos, &EntityType::SPIDER));
    let skeleton = SkeletonEntityBase::new(Entity::new(world.clone(), pos, &EntityType::SKELETON));
    for entity in [spider.get_entity(), skeleton.get_entity()] {
        entity.on_ground.store(true, Ordering::Relaxed);
    }
    world.spawn_entity(spider.clone());
    world.spawn_entity(skeleton.clone());
    spider
        .get_entity()
        .add_passenger(spider.clone(), skeleton.clone());

    let wolf = WolfEntity::new(Entity::new(
        world.clone(),
        Vector3::new(2.5, 64.0, 0.5),
        &EntityType::WOLF,
    ));
    wolf.get_entity().on_ground.store(true, Ordering::Relaxed);
    world.spawn_entity(wolf);

    // The flee route belongs to the spider, so it survives the next continue check.
    let mut fleeing_ticks = 0;
    for tick in 1..=40 {
        skeleton
            .get_entity()
            .tick_count
            .store(tick, Ordering::Relaxed);
        skeleton.mob_entity.server_ai_step(&*skeleton, &*skeleton);
        if spider.is_navigator_idle() {
            fleeing_ticks = 0;
        } else {
            fleeing_ticks += 1;
        }
        if fleeing_ticks > 4 {
            break;
        }
    }
    world.level.shutdown().await;

    assert!(
        fleeing_ticks > 4,
        "the jockey never kept a flee route on its spider"
    );
    assert!(
        skeleton
            .mob_entity
            .navigator
            .lock()
            .map_err(|e| e.to_string())?
            .is_idle(),
        "the rider planned the flee on its own navigator"
    );
    Ok(())
}
