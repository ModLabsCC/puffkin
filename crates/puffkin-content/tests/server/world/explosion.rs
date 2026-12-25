use puffkin_core::block::entities::creaking_heart::CreakingHeartBlockEntity;
use puffkin_core::entity::mob::creaking::CreakingEntity;
use puffkin_core::entity::{Entity, EntityBase};
use puffkin_core::plugin::api::events::EventPriority;
use puffkin_core::plugin::api::events::block::block_drop_item::BlockDropItemEvent;
use puffkin_core::plugin::api::events::world::generic_game::GenericGameEvent;
use puffkin_core::plugin::{BoxFuture, EventRwHandler};
use puffkin_core::server::Server;
use puffkin_core::world::explosion::{
    BlockInteraction, Explosion, SimpleExplosionDamageCalculator,
};
use puffkin_data::Block;
use puffkin_data::block_properties::CreakingHeartLikeProperties;
use puffkin_data::dimension::Dimension;
use puffkin_data::entity::EntityType;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
use puffkin_world::chunk::ChunkData;
use puffkin_world::world::BlockFlags;
use std::sync::Arc;

struct ReplantHeart(BlockPos);

impl EventRwHandler<GenericGameEvent> for ReplantHeart {
    fn handle<'a>(
        &'a self,
        server: &'a Arc<Server>,
        event: &'a mut GenericGameEvent,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if event.event_key == "entity_die" {
                let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
                let mut props = CreakingHeartLikeProperties::from_state_id(
                    Block::CREAKING_HEART.default_state.id,
                );
                props.natural = !props.natural;
                world.set_block_state(
                    &self.0,
                    props.to_state_id(&Block::CREAKING_HEART),
                    BlockFlags::NOTIFY_ALL,
                );
            }
        })
    }
}

impl EventRwHandler<BlockDropItemEvent> for ReplantHeart {
    fn handle<'a>(
        &'a self,
        _server: &'a Arc<Server>,
        event: &'a mut BlockDropItemEvent,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if event.block_pos == self.0 {
                event.world.set_block_state(
                    &self.0,
                    Block::CREAKING_HEART.default_state.id,
                    BlockFlags::NOTIFY_ALL,
                );
            }
        })
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn destructive_explosion_preserves_creaking_hearts_replanted_by_listeners()
-> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let server = crate::test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let position = BlockPos::new(8, 64, 8);
    let chunk_pos = position.chunk_position();
    world
        .level
        .loaded_chunks
        .insert(chunk_pos, ChunkData::empty_sync(chunk_pos.x, chunk_pos.y));
    let heart_state = Block::CREAKING_HEART.default_state.id;
    world.set_block_state(&position, heart_state, BlockFlags::NOTIFY_ALL);
    let block_entity = world.get_block_entity(&position).ok_or("missing heart")?;
    let heart = block_entity
        .as_any()
        .downcast_ref::<CreakingHeartBlockEntity>()
        .ok_or("wrong heart type")?;
    let protector = CreakingEntity::new(Entity::new(
        world.clone(),
        Vector3::new(11.5, 64.0, 8.5),
        &EntityType::CREAKING,
    ));
    protector.set_transient(position);
    assert!(world.spawn_entity(protector.clone()));
    assert!(heart.try_adopt_legacy_protector(&world, &protector));
    assert!(heart.is_protector(protector.get_entity().entity_uuid));
    assert!(!protector.is_tearing_down());

    let explode = |interaction| {
        Explosion::new(6.0, position.to_centered_f64(), interaction)
            .with_damage_calculator(Arc::new(SimpleExplosionDamageCalculator::new(
                true, false, None, None,
            )))
            .explode(&world)
    };
    assert!(explode(BlockInteraction::TriggerBlock) > 0);
    assert_eq!(world.get_block_state_id(&position), heart_state);
    assert!(!protector.is_tearing_down());

    let listener = Arc::new(ReplantHeart(position));
    server
        .plugin_manager
        .register_blocking::<GenericGameEvent, _>(listener.clone(), EventPriority::Normal, None);
    assert!(explode(BlockInteraction::Destroy) > 0);
    assert!(protector.is_tearing_down());
    assert!(!protector.get_entity().is_removed());
    let next = world
        .get_block_entity(&position)
        .ok_or("missing death replacement")?;
    assert!(!Arc::ptr_eq(&block_entity, &next));
    assert_ne!(world.get_block_state_id(&position), heart_state);

    server
        .plugin_manager
        .register_blocking::<BlockDropItemEvent, _>(listener, EventPriority::Normal, None);
    assert!(explode(BlockInteraction::Destroy) > 0);
    assert_eq!(world.get_block_state_id(&position), heart_state);
    let last = world
        .get_block_entity(&position)
        .ok_or("missing loot replacement")?;
    assert!(!Arc::ptr_eq(&next, &last));
    world.level.shutdown().await;
    Ok(())
}
