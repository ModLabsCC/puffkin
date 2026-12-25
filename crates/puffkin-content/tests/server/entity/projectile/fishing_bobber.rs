use crate::test_support::{java_sound_recipient, server};
use puffkin_core::entity::item::ItemEntity;
use puffkin_core::entity::projectile::fishing_bobber::FishingBobberEntity;
use puffkin_core::entity::{Entity, EntityBase};
use puffkin_core::item::ItemBehaviour;
use puffkin_core::plugin::api::events::EventPriority;
use puffkin_core::plugin::player::fish::{PlayerFishEvent, PlayerFishState};
use puffkin_core::plugin::{BoxFuture, EventRwHandler};
use puffkin_core::server::Server;
use puffkin_data::data_component_impl::DamageImpl;
use puffkin_data::dimension::Dimension;
use puffkin_data::entity::EntityType;
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::statistic::StatisticCategory;
use puffkin_items::fishing_rod::FishingRodItem;
use puffkin_util::Hand;
use std::sync::Arc;
use std::sync::atomic::Ordering;

struct CaughtFishCanceller;

impl EventRwHandler<PlayerFishEvent> for CaughtFishCanceller {
    fn handle<'a>(
        &'a self,
        _server: &'a Arc<Server>,
        event: &'a mut PlayerFishEvent,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if event.state == PlayerFishState::CaughtFish {
                event.cancelled = true;
            }
        })
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn spawn_packet_carries_owner_id() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let (player, _peer) = java_sound_recipient(&server, &world, "Fisher")?;
    let entity = Entity::new(
        world.clone(),
        player.position(),
        &EntityType::FISHING_BOBBER,
    );
    let hook = FishingBobberEntity::new(entity, &player, 0.0, 0.0, 0, 0, Hand::Right);
    let owner_id = player.get_entity().entity_id;
    assert_eq!(hook.entity.create_spawn_packet().data.0, owner_id);
    assert_eq!(hook.java_spawn_data().0, owner_id);
    player.remove().await;
    server.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn casting_and_reeling_count_as_one_rod_use() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let (player, _peer) = java_sound_recipient(&server, &world, "Fisher")?;
    let rod = ItemStack::new(1, &Item::FISHING_ROD);
    player.inventory.set_stack_in_hand(Hand::Right, rod);

    player.set_client_loaded(true);
    let client = player.client.java().ok_or("missing Java client")?;
    let use_rod = |sequence| {
        client.handle_use_item(
            &player,
            &puffkin_protocol::java::server::play::SUseItem {
                hand: puffkin_protocol::VarInt(0),
                sequence: puffkin_protocol::VarInt(sequence),
                yaw: 0.0,
                pitch: 0.0,
            },
            &server,
        );
    };
    use_rod(1);

    let bobber_id = player.fishing_bobber.load(Ordering::Relaxed);
    assert_ne!(bobber_id, -1);
    let bobber = world
        .get_entity_by_id(bobber_id)
        .ok_or("spawned bobber is missing from the world")?;
    let hook = bobber
        .cast_any()
        .downcast_ref::<FishingBobberEntity>()
        .ok_or("player bobber id does not point to a fishing bobber")?;
    assert_eq!(
        hook.entity.create_spawn_packet().data.0,
        player.get_entity().entity_id
    );
    let uses = || player.get_stat(StatisticCategory::Used, i32::from(Item::FISHING_ROD.id));
    assert_eq!(uses(), 1);
    use_rod(2);
    assert!(hook.entity.is_removed());
    assert_eq!(uses(), 1);
    player.remove().await;
    server.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hooked_cod_awards_fishy_business() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let (player, _peer) = java_sound_recipient(&server, &world, "Fisher")?;
    player
        .advancements
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .set_player(&player);
    let rod = ItemStack::new(1, &Item::FISHING_ROD);
    player.inventory.set_stack_in_hand(Hand::Right, rod.clone());
    let entity = Entity::new(
        world.clone(),
        player.position(),
        &EntityType::FISHING_BOBBER,
    );
    let hook = FishingBobberEntity::new(entity, &player, 0.0, 0.0, 0, 0, Hand::Right);
    let cod = Arc::new(ItemEntity::new(
        Entity::new(world.clone(), player.position(), &EntityType::ITEM),
        ItemStack::new(1, &Item::COD),
    ));
    assert!(world.spawn_entity(cod.clone()));
    hook.set_hooked_entity(Some(cod.get_entity()));
    assert_eq!(hook.reel_in(&player, &rod, Hand::Right), 3);
    assert!(player.has_advancement(puffkin_data::Advancement::HUSBANDRY_FISHY_BUSINESS));
    player.remove().await;
    server.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn catching_fish_drops_loot_and_clears_owner() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let (player, _peer) = java_sound_recipient(&server, &world, "Fisher")?;
    let rod = ItemStack::new(1, &Item::FISHING_ROD);
    player.inventory.set_stack_in_hand(Hand::Right, rod.clone());
    let entity = Entity::new(
        world.clone(),
        player.position(),
        &EntityType::FISHING_BOBBER,
    );
    let hook = Arc::new(FishingBobberEntity::new(
        entity,
        &player,
        0.0,
        0.0,
        0,
        0,
        Hand::Right,
    ));
    let hook_id = hook.entity.entity_id;
    let hook_entity: Arc<dyn EntityBase> = hook.clone();
    assert!(world.spawn_entity(hook_entity));
    player.fishing_bobber.store(hook_id, Ordering::Relaxed);
    hook.bite_countdown.store(20, Ordering::Relaxed);

    FishingRodItem.normal_use_with_hand(&Item::FISHING_ROD, &player, 0.0, 0.0, Hand::Right);
    assert!(hook.entity.is_removed());
    assert_eq!(player.fishing_bobber.load(Ordering::Relaxed), -1);
    assert!(
        world
            .entities
            .load()
            .iter()
            .any(|entity| entity.get_entity().entity_type == &EntityType::ITEM)
    );
    let damaged_rod = player.inventory.get_stack_in_hand(Hand::Right);
    assert_eq!(
        damaged_rod
            .get_data_component::<DamageImpl>()
            .map(|damage| damage.damage),
        Some(1)
    );
    player.remove().await;
    server.shutdown().await;
    Ok(())
}

struct InGroundCanceller;

impl EventRwHandler<PlayerFishEvent> for InGroundCanceller {
    fn handle<'a>(
        &'a self,
        _server: &'a Arc<Server>,
        event: &'a mut PlayerFishEvent,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if event.state == PlayerFishState::InGround {
                event.cancelled = true;
            }
        })
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancelled_caught_fish_keeps_hook_and_rod() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let (player, _peer) = java_sound_recipient(&server, &world, "Fisher")?;
    let rod = ItemStack::new(1, &Item::FISHING_ROD);
    player.inventory.set_stack_in_hand(Hand::Right, rod.clone());
    let entity = Entity::new(
        world.clone(),
        player.position(),
        &EntityType::FISHING_BOBBER,
    );
    let hook = Arc::new(FishingBobberEntity::new(
        entity,
        &player,
        0.0,
        0.0,
        0,
        0,
        Hand::Right,
    ));
    let hook_id = hook.entity.entity_id;
    let hook_entity: Arc<dyn EntityBase> = hook.clone();
    assert!(world.spawn_entity(hook_entity));
    player.fishing_bobber.store(hook_id, Ordering::Relaxed);
    hook.bite_countdown.store(20, Ordering::Relaxed);
    server.plugin_manager.register_blocking(
        Arc::new(CaughtFishCanceller),
        EventPriority::Normal,
        None,
    );

    FishingRodItem.normal_use_with_hand(&Item::FISHING_ROD, &player, 0.0, 0.0, Hand::Right);

    assert!(!hook.entity.is_removed());
    assert_eq!(player.fishing_bobber.load(Ordering::Relaxed), hook_id);
    assert!(
        !world
            .entities
            .load()
            .iter()
            .any(|entity| entity.get_entity().entity_type == &EntityType::ITEM)
    );
    assert_eq!(
        player
            .inventory
            .get_stack_in_hand(Hand::Right)
            .get_data_component::<DamageImpl>()
            .map(|damage| damage.damage),
        Some(0)
    );
    player.remove().await;
    server.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancelled_in_ground_keeps_catch_and_bobber() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let (player, _peer) = java_sound_recipient(&server, &world, "Fisher")?;
    let rod = ItemStack::new(1, &Item::FISHING_ROD);
    player.inventory.set_stack_in_hand(Hand::Right, rod);
    let entity = Entity::new(
        world.clone(),
        player.position(),
        &EntityType::FISHING_BOBBER,
    );
    let hook = Arc::new(FishingBobberEntity::new(
        entity,
        &player,
        0.0,
        0.0,
        0,
        0,
        Hand::Right,
    ));
    let hook_id = hook.entity.entity_id;
    let hook_entity: Arc<dyn EntityBase> = hook.clone();
    assert!(world.spawn_entity(hook_entity));
    player.fishing_bobber.store(hook_id, Ordering::Relaxed);
    hook.bite_countdown.store(20, Ordering::Relaxed);
    hook.entity.on_ground.store(true, Ordering::Relaxed);
    server.plugin_manager.register_blocking(
        Arc::new(InGroundCanceller),
        EventPriority::Normal,
        None,
    );

    FishingRodItem.normal_use_with_hand(&Item::FISHING_ROD, &player, 0.0, 0.0, Hand::Right);

    assert!(!hook.entity.is_removed());
    assert_eq!(player.fishing_bobber.load(Ordering::Relaxed), hook_id);
    assert!(
        !world
            .entities
            .load()
            .iter()
            .any(|entity| entity.get_entity().entity_type == &EntityType::ITEM)
    );
    assert_eq!(
        player
            .inventory
            .get_stack_in_hand(Hand::Right)
            .get_data_component::<DamageImpl>()
            .map(|damage| damage.damage),
        Some(0)
    );
    player.remove().await;
    server.shutdown().await;
    Ok(())
}
