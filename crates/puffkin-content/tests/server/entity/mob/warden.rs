use crate::test_support;
use puffkin_core::block::common::sculk_shrieker;
use puffkin_core::entity::EntityBase;
use puffkin_core::plugin::api::events::EventPriority;
use puffkin_core::plugin::api::events::entity::entity_pose_change::EntityPoseChangeEvent;
use puffkin_core::plugin::api::events::entity::entity_spawn::EntitySpawnEvent;
use puffkin_core::plugin::{BoxFuture, EventRwHandler};
use puffkin_core::server::Server;
use puffkin_data::entity::{EntityPose, EntityType};
use puffkin_nbt::compound::NbtCompound;
use puffkin_util::math::position::BlockPos;
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering};

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[derive(Default)]
struct SpawnOrder {
    emerging: AtomicI32,
    spawning: AtomicI32,
}

impl EventRwHandler<EntityPoseChangeEvent> for SpawnOrder {
    fn handle<'a>(
        &'a self,
        _: &'a Arc<Server>,
        event: &'a mut EntityPoseChangeEvent,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if event.pose == (EntityPose::Emerging as u8).to_string() {
                self.emerging.store(event.entity_id, Ordering::Relaxed);
            }
        })
    }
}

impl EventRwHandler<EntitySpawnEvent> for SpawnOrder {
    fn handle<'a>(
        &'a self,
        _: &'a Arc<Server>,
        event: &'a mut EntitySpawnEvent,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if event.entity_type == "minecraft:warden" {
                self.spawning
                    .store(self.emerging.load(Ordering::Relaxed), Ordering::Relaxed);
            }
        })
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fourth_warning_requires_space_for_the_standing_warden() -> TestResult {
    use puffkin_blocks::sculk::sculk_shrieker::SculkShriekerBlock;
    use puffkin_core::{
        block::{BlockBehaviour, OnScheduledTickArgs},
        entity::mob::warden_spawn_tracker::WardenSpawnTracker,
    };
    use puffkin_data::{
        Block, block_properties::SculkShriekerLikeProperties, dimension::Dimension,
    };
    use puffkin_world::{chunk::ChunkData, world::BlockFlags};

    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let pos = BlockPos::new(8, 64, 8);
    world
        .level
        .loaded_chunks
        .insert(pos.chunk_position(), ChunkData::empty_sync(0, 0));
    let order = Arc::new(SpawnOrder::default());
    server
        .plugin_manager
        .register_blocking::<EntityPoseChangeEvent, _>(order.clone(), EventPriority::Normal, None);
    server
        .plugin_manager
        .register_blocking::<EntitySpawnEvent, _>(order.clone(), EventPriority::Normal, None);
    let (player, _peer) = test_support::java_sound_recipient(&server, &world, "Warning")?;
    player
        .get_entity()
        .set_pos(pos.to_centered_f64().add_raw(7.0, 0.0, 0.0));
    let block = &Block::SCULK_SHRIEKER;
    let mut props = SculkShriekerLikeProperties::default(block);
    props.can_summon = true;
    world.set_block_state(&pos, props.to_state_id(block), BlockFlags::NOTIFY_ALL);
    for obstructed in [true, false] {
        for x in -5..=5 {
            for z in -5..=5 {
                world.set_block_state(
                    &pos.add(x, -1, z),
                    Block::STONE.default_state.id,
                    BlockFlags::FORCE_STATE,
                );
                for y in 2..=7 {
                    let ceiling = if obstructed {
                        &Block::STONE
                    } else {
                        &Block::AIR
                    };
                    world.set_block_state(
                        &pos.add(x, y, z),
                        ceiling.default_state.id,
                        BlockFlags::FORCE_STATE,
                    );
                }
            }
        }
        let mut warning = NbtCompound::new();
        warning.put_int("warning_level", 3);
        *player
            .warden_spawn_tracker
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            WardenSpawnTracker::from_nbt(&warning);
        sculk_shrieker::try_shriek(&world, &pos, &player);
        assert!(
            SculkShriekerLikeProperties::from_state_id(world.get_block_state(&pos).id).shrieking
        );
        SculkShriekerBlock.on_scheduled_tick(OnScheduledTickArgs {
            world: &world,
            block,
            state_id: world.get_block_state_id(&pos),
            position: &pos,
        });
        let entities = world.entities.load();
        let mut wardens = entities
            .iter()
            .filter(|entity| entity.get_entity().entity_type == &EntityType::WARDEN);
        if !obstructed {
            let summoned = wardens.next().ok_or("missing Warden")?;
            assert_eq!(
                order.spawning.load(Ordering::Relaxed),
                summoned.get_entity().entity_id
            );
            assert_eq!(summoned.get_entity().pose.load(), EntityPose::Emerging);
            assert_eq!(summoned.java_spawn_data().0, 1);
        }
        assert!(wardens.next().is_none());
    }
    world.level.shutdown().await;
    Ok(())
}
