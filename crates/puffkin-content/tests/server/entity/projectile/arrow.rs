use puffkin_core::entity::projectile::arrow::ArrowEntity;
use puffkin_data::data_component_impl::PotionContentsImpl;
use puffkin_data::entity::EntityType;
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;

#[tokio::test]
async fn weapon_enchantments_apply_on_hit() -> Result<(), Box<dyn std::error::Error>> {
    use crate::test_support::server;
    use puffkin_core::entity::mob::Mob;
    use puffkin_core::entity::projectile::arrow::{ArrowPickup, ProjectileHit};
    use puffkin_core::entity::{Entity, EntityBase};
    use puffkin_data::Enchantment;
    use puffkin_data::data_component_impl::EnchantmentsImpl;
    use puffkin_data::dimension::Dimension;
    use puffkin_mobs::passive::cow::CowEntity;
    use puffkin_util::math::vector2::Vector2;
    use puffkin_util::math::vector3::Vector3;
    use puffkin_world::chunk::ChunkData;
    use std::borrow::Cow;
    use std::sync::atomic::Ordering;

    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    world
        .level
        .loaded_chunks
        .insert(Vector2::new(0, 0), ChunkData::empty_sync(0, 0));

    let shooter = CowEntity::new(Entity::new(
        world.clone(),
        Vector3::new(0.5, 64.0, 0.5),
        &EntityType::COW,
    ));
    let mut bow = ItemStack::new(1, &Item::BOW);
    bow.set_data_component(EnchantmentsImpl {
        enchantment: Cow::Owned(vec![
            (&Enchantment::POWER, 2),
            (&Enchantment::PUNCH, 1),
            (&Enchantment::PIERCING, 1),
        ]),
    });
    let arrow = ArrowEntity::new_shot_with_weapon(
        Entity::new(
            world.clone(),
            Vector3::new(1.5, 64.5, 0.5),
            &EntityType::ARROW,
        ),
        shooter.get_entity(),
        &ItemStack::new(1, &Item::ARROW),
        &bow,
        ArrowPickup::Allowed,
    );
    assert!((arrow.get_base_damage() - ArrowEntity::ARROW_BASE_DAMAGE).abs() < 1.0e-9);
    assert_eq!(arrow.pierce_level.load(Ordering::Relaxed), 1);
    arrow.entity.velocity.store(Vector3::new(1.0, 0.0, 0.0));

    let plain_arrow = ArrowEntity::new_shot_with_weapon(
        Entity::new(
            world.clone(),
            Vector3::new(1.5, 64.5, 0.5),
            &EntityType::ARROW,
        ),
        shooter.get_entity(),
        &ItemStack::new(1, &Item::ARROW),
        &ItemStack::new(1, &Item::BOW),
        ArrowPickup::Allowed,
    );
    plain_arrow
        .entity
        .velocity
        .store(Vector3::new(1.0, 0.0, 0.0));
    let plain_victim = CowEntity::new(Entity::new(
        world.clone(),
        Vector3::new(2.5, 64.0, 0.5),
        &EntityType::COW,
    ));
    world.add_entity_silent(plain_victim.clone());
    plain_arrow.on_hit(ProjectileHit::Entity {
        entity: plain_victim.clone(),
        hit_pos: plain_victim.get_entity().pos.load(),
        normal: Vector3::new(-1.0, 0.0, 0.0),
    });
    let plain_vx = plain_victim.get_entity().velocity.load().x;

    let victim = CowEntity::new(Entity::new(
        world.clone(),
        Vector3::new(2.5, 64.0, 0.5),
        &EntityType::COW,
    ));
    world.add_entity_silent(victim.clone());
    let before_health = victim.get_mob_entity().living_entity.health.load();
    arrow.on_hit(ProjectileHit::Entity {
        entity: victim.clone(),
        hit_pos: victim.get_entity().pos.load(),
        normal: Vector3::new(-1.0, 0.0, 0.0),
    });
    // Base damage 2.0 + Power II (2 * 0.5 + 0.5) = 3.5 -> ceil = 4 damage.
    assert_eq!(
        victim.get_mob_entity().living_entity.health.load(),
        before_health - 4.0
    );
    assert!(victim.get_entity().velocity.load().x > plain_vx);

    server.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn spectral_arrow_uses_duration_and_ignores_potion_contents()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::test_support::server;
    use puffkin_core::entity::mob::Mob;
    use puffkin_core::entity::projectile::arrow::{ArrowPickup, ProjectileHit};
    use puffkin_core::entity::{Entity, EntityBase};
    use puffkin_data::data_component_impl::StatusEffectInstance;
    use puffkin_data::dimension::Dimension;
    use puffkin_data::effect::StatusEffect;
    use puffkin_mobs::passive::cow::CowEntity;
    use puffkin_util::math::vector2::Vector2;
    use puffkin_util::math::vector3::Vector3;
    use puffkin_world::chunk::ChunkData;
    use std::borrow::Cow;
    use std::sync::atomic::Ordering;

    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    world
        .level
        .loaded_chunks
        .insert(Vector2::new(0, 0), ChunkData::empty_sync(0, 0));

    let mut spectral_stack = ItemStack::new(1, &Item::SPECTRAL_ARROW);
    spectral_stack.set_data_component(PotionContentsImpl {
        potion_id: None,
        custom_color: None,
        custom_effects: vec![StatusEffectInstance {
            effect_id: Cow::Borrowed(StatusEffect::SPEED.minecraft_name),
            amplifier: 0,
            duration: 200,
            ambient: false,
            show_particles: true,
            show_icon: true,
        }],
        custom_name: None,
    });
    let spectral = ArrowEntity::new_with_item(
        Entity::new(
            world.clone(),
            Vector3::new(1.5, 64.5, 2.5),
            &EntityType::SPECTRAL_ARROW,
        ),
        None,
        &spectral_stack,
        ArrowPickup::Disallowed,
    );
    spectral.duration.store(80, Ordering::Relaxed);
    spectral.entity.velocity.store(Vector3::new(1.0, 0.0, 0.0));

    let spectral_victim = CowEntity::new(Entity::new(
        world.clone(),
        Vector3::new(2.5, 64.0, 2.5),
        &EntityType::COW,
    ));
    world.add_entity_silent(spectral_victim.clone());
    spectral.on_hit(ProjectileHit::Entity {
        entity: spectral_victim.clone(),
        hit_pos: spectral_victim.get_entity().pos.load(),
        normal: Vector3::new(-1.0, 0.0, 0.0),
    });
    let living = &spectral_victim.get_mob_entity().living_entity;
    assert_eq!(
        living
            .get_effect(&StatusEffect::GLOWING)
            .map(|effect| effect.duration),
        Some(80)
    );
    assert!(!living.has_effect(&StatusEffect::SPEED));

    server.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancelled_hit_passes_entities_and_keeps_blocks_from_reacting()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::test_support::server;
    use puffkin_core::entity::mob::Mob;
    use puffkin_core::entity::projectile::HitSurface;
    use puffkin_core::entity::projectile::arrow::{ArrowPickup, ProjectileHit};
    use puffkin_core::entity::projectile::{HitOutcome, hit_target_or_deflect_self};
    use puffkin_core::entity::{Entity, EntityBase};
    use puffkin_core::plugin::api::events::EventPriority;
    use puffkin_core::plugin::api::events::entity::projectile_hit::ProjectileHitEvent;
    use puffkin_core::plugin::{BoxFuture, EventRwHandler};
    use puffkin_core::server::Server;
    use puffkin_data::Enchantment;
    use puffkin_data::data_component_impl::EnchantmentsImpl;
    use puffkin_data::dimension::Dimension;
    use puffkin_data::{Block, BlockDirection};
    use puffkin_mobs::passive::cow::CowEntity;
    use puffkin_util::math::position::BlockPos;
    use puffkin_util::math::vector3::Vector3;
    use puffkin_world::chunk::ChunkData;
    use puffkin_world::world::BlockFlags;
    use std::borrow::Cow;
    use std::sync::Arc;
    use std::sync::atomic::AtomicUsize;
    use std::sync::atomic::Ordering;

    struct CancelHits(AtomicUsize);
    impl EventRwHandler<ProjectileHitEvent> for CancelHits {
        fn handle<'a>(
            &'a self,
            _: &'a Arc<Server>,
            event: &'a mut ProjectileHitEvent,
        ) -> BoxFuture<'a, ()> {
            Box::pin(async move {
                self.0.fetch_add(1, Ordering::Relaxed);
                event.cancelled = true;
            })
        }
    }

    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let tnt = BlockPos::new(8, 64, 0);
    world
        .level
        .loaded_chunks
        .insert(tnt.chunk_position(), ChunkData::empty_sync(0, 0));
    world.set_block_state(&tnt, Block::TNT.default_state.id, BlockFlags::NOTIFY_ALL);
    let handler = Arc::new(CancelHits(AtomicUsize::new(0)));
    server
        .plugin_manager
        .register_blocking(handler.clone(), EventPriority::Normal, None);

    let cow = |x| {
        CowEntity::new(Entity::new(
            world.clone(),
            Vector3::new(x, 64.0, 0.5),
            &EntityType::COW,
        ))
    };
    let shooter = cow(0.5);
    let target = cow(3.5);
    world.add_entity_silent(target.clone());
    let mut crossbow = ItemStack::new(1, &Item::CROSSBOW);
    crossbow.set_data_component(EnchantmentsImpl {
        enchantment: Cow::Owned(vec![(&Enchantment::PIERCING, 1)]),
    });
    let arrow = ArrowEntity::new_shot_with_weapon(
        Entity::new(
            world.clone(),
            Vector3::new(1.5, 64.5, 0.5),
            &EntityType::ARROW,
        ),
        shooter.get_entity(),
        &ItemStack::new(1, &Item::ARROW),
        &crossbow,
        ArrowPickup::Allowed,
    );
    arrow.entity.velocity.store(Vector3::new(4.0, 0.0, 0.0));
    let health = target.get_mob_entity().living_entity.health.load();

    arrow.tick(&arrow, &server);
    assert_eq!(handler.0.load(Ordering::Relaxed), 1);
    assert_eq!(target.get_mob_entity().living_entity.health.load(), health);
    // Shot from the cow at 0.5, it ends up behind the one at 3.5.
    assert!(arrow.entity.pos.load().x > 4.0);

    arrow.set_on_fire_for(5.0);
    let hit = ProjectileHit::Block {
        pos: tnt,
        face: BlockDirection::West,
        hit_pos: Vector3::new(8.0, 64.5, 0.5),
        normal: Vector3::new(-1.0, 0.0, 0.0),
        surface: HitSurface::Block,
    };
    assert_eq!(
        hit_target_or_deflect_self(&arrow, hit, &server),
        HitOutcome::Hit
    );
    assert_eq!(handler.0.load(Ordering::Relaxed), 2);
    assert_eq!(world.get_block(&tnt), &Block::TNT);
    assert!(arrow.flight.is_in_ground());

    world.level.shutdown().await;
    Ok(())
}
