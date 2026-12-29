mod bat;
mod lifecycle_tests;
mod piglin_ai;
mod raider;
mod shulker;
mod species_data;
mod warden;

use crate::test_support::{server, world};
use puffkin_core::entity::ai::brain::activity::ActivityData;
use puffkin_core::entity::mob::{Brain, Mob, MobEntity, TargetReason, types};
use puffkin_core::entity::{Entity, EntityBase};
use puffkin_core::plugin::api::events::EventPriority;
use puffkin_core::plugin::api::events::entity::entity_target::EntityTargetEvent;
use puffkin_core::plugin::{BoxFuture, EventRwHandler};
use puffkin_core::server::Server;
use puffkin_core::world::World;
use puffkin_data::data_component_impl::EquipmentSlot;
use puffkin_data::dimension::Dimension;
use puffkin_data::entity::EntityType;
use puffkin_data::environment_attribute::Activity;
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_mobs::ai::brain::behavior::start_attacking;
use puffkin_mobs::mob::zombie::zombie::ZombieEntity;
use puffkin_util::math::vector3::Vector3;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

type TestResult = Result<(), Box<dyn std::error::Error>>;

struct BrainMob(MobEntity);

impl Mob for BrainMob {
    fn get_mob_entity(&self) -> &MobEntity {
        &self.0
    }
}

struct ReviewTarget {
    actor: Arc<BrainMob>,
    candidate_id: i32,
    redirect_to: Arc<dyn EntityBase>,
    calls: AtomicUsize,
}

impl EventRwHandler<EntityTargetEvent> for ReviewTarget {
    fn handle<'a>(
        &'a self,
        _server: &'a Arc<Server>,
        event: &'a mut EntityTargetEvent,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            assert_eq!(event.reason, TargetReason::ClosestEntity);
            assert_eq!(event.target_id, Some(self.candidate_id));
            match self.calls.fetch_add(1, Ordering::Relaxed) {
                0 => event.cancelled = true,
                1 => event.target_id = Some(self.redirect_to.get_entity().entity_id),
                2 | 5 => self.actor.0.set_target(Some(self.redirect_to.clone())),
                3 | 6 => self.actor.0.set_target(None),
                7 => {
                    self.actor.0.set_target(None);
                    self.actor.0.set_target(Some(self.redirect_to.clone()));
                }
                _ => {
                    let mut replacement = Brain::default();
                    replacement.register_memory(types::ATTACK_TARGET.id());
                    replacement.register_memory(types::LAST_SLEPT.id());
                    replacement.set(types::LAST_SLEPT, 123);
                    self.actor.0.set_brain(replacement);
                }
            }
        })
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn brain_target_events_can_veto_redirect_and_replace_the_brain() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let mut body = MobEntity::new(Entity::new(
        world.clone(),
        Vector3::new(0.0, 64.0, 0.0),
        &EntityType::ZOMBIE,
    ));
    body.brain_attack_target_filter = Some(|_| true);
    let actor = Arc::new(BrainMob(body));
    let candidate = zombie(&world, 64.0);
    let candidate_id = candidate.get_entity().entity_id;
    let proposed = candidate.clone();
    let redirected = zombie(&world, 64.0);
    let redirect_to = redirected.get_entity().entity_id;
    world.add_entity_silent(redirected.clone());
    let mut brain = Brain::default();
    brain.add_activity(ActivityData::with_priority_start(
        Activity::Core,
        0,
        vec![Box::new(start_attacking::create_with_reason(
            |_| true,
            move |_| Some(candidate.clone()),
            |_| TargetReason::ClosestEntity,
        ))],
    ));
    brain.set(types::CANT_REACH_WALK_TARGET_SINCE, 7);
    actor.0.set_brain(brain);
    let listener = Arc::new(ReviewTarget {
        actor: actor.clone(),
        candidate_id,
        redirect_to: redirected,
        calls: AtomicUsize::new(0),
    });
    server
        .plugin_manager
        .register_blocking::<EntityTargetEvent, _>(listener.clone(), EventPriority::Normal, None);

    actor.0.tick_brain(actor.as_ref());
    actor.0.with_brain(actor.as_ref(), |brain| {
        assert!(brain.get(types::ATTACK_TARGET).is_none());
        assert_eq!(brain.get(types::CANT_REACH_WALK_TARGET_SINCE), Some(&7));
    });
    actor.0.tick_brain(actor.as_ref());
    actor.0.with_brain(actor.as_ref(), |brain| {
        assert_eq!(
            brain
                .get(types::ATTACK_TARGET)
                .map(|target| target.get_entity().entity_id),
            Some(redirect_to),
        );
        assert!(brain.get(types::CANT_REACH_WALK_TARGET_SINCE).is_none());
    });
    actor.0.with_brain(actor.as_ref(), |brain| {
        brain.set(types::CANT_REACH_WALK_TARGET_SINCE, 9);
    });
    actor.0.set_target(None);
    actor.0.tick_brain(actor.as_ref());
    actor.0.with_brain(actor.as_ref(), |brain| {
        assert_eq!(
            brain
                .get(types::ATTACK_TARGET)
                .map(|target| target.get_entity().entity_id),
            Some(redirect_to),
        );
        assert_eq!(brain.get(types::CANT_REACH_WALK_TARGET_SINCE), Some(&9));
    });
    actor.0.set_target(None);
    actor.0.tick_brain(actor.as_ref());
    actor.0.with_brain(actor.as_ref(), |brain| {
        assert!(brain.get(types::ATTACK_TARGET).is_none());
        assert_eq!(brain.get(types::CANT_REACH_WALK_TARGET_SINCE), Some(&9));
    });
    actor.0.tick_brain(actor.as_ref());
    assert_eq!(listener.calls.load(Ordering::Relaxed), 5);
    actor.0.with_brain(actor.as_ref(), |brain| {
        assert_eq!(brain.get(types::LAST_SLEPT), Some(&123));
        assert!(brain.get(types::ATTACK_TARGET).is_none());
    });
    // Creaking gaze changes its target synchronously, outside the Brain tick.
    let try_change = || {
        assert!(!actor.set_mob_target(Some(proposed.clone()), TargetReason::ClosestEntity));
        actor
            .0
            .stored_target()
            .map(|target| target.get_entity().entity_id)
    };
    assert_eq!(try_change(), Some(redirect_to));
    actor.0.set_target(None);
    assert_eq!(try_change(), None);
    actor.0.set_target(Some(listener.redirect_to.clone()));
    assert_eq!(try_change(), Some(redirect_to));
    actor.0.set_target(None);
    assert_eq!(try_change(), None);
    assert_eq!(listener.calls.load(Ordering::Relaxed), 9);
    server.shutdown().await;
    Ok(())
}

fn zombie(world: &Arc<World>, y: f64) -> Arc<ZombieEntity> {
    ZombieEntity::new(Entity::new(
        world.clone(),
        Vector3::new(0.0, y, 0.0),
        &EntityType::ZOMBIE,
    ))
}

fn player_at(world: &Arc<World>, x: f64, y: f64) -> Entity {
    Entity::new(world.clone(), Vector3::new(x, y, 0.0), &EntityType::PLAYER)
}

fn reaches(world: &Arc<World>, zombie: &ZombieEntity, dx: f64, dy: f64) -> bool {
    let y = zombie.get_entity().pos.load().y + dy;
    zombie.is_in_attack_range(&player_at(world, dx, y))
}

#[tokio::test]
async fn zombie_reach_matches_vanilla() -> TestResult {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let zombie = zombie(&world, 64.0);
    // Half widths 0.3 + 0.3 plus the reach: sqrt(2.04) between the centres
    assert!(reaches(&world, &zombie, 1.428, 0.0));
    assert!(!reaches(&world, &zombie, 1.429, 0.0));
    // No vertical reach: only the zombie's own 1.95 height and the player's 1.8
    assert!(reaches(&world, &zombie, 1.0, 1.94));
    assert!(!reaches(&world, &zombie, 1.0, 1.951));
    assert!(reaches(&world, &zombie, 1.0, -1.79));
    assert!(!reaches(&world, &zombie, 1.0, -1.801));
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn spear_reach_uses_mob_factor_and_min_range() -> TestResult {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let zombie = zombie(&world, 64.0);
    zombie
        .get_mob_entity()
        .living_entity
        .entity_equipment
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .put(
            &EquipmentSlot::MAIN_HAND,
            ItemStack::new(1, &Item::IRON_SPEAR),
        );
    // Spear 2.0..4.5 at mob factor 0.5: 1.0..2.25 past the 0.6 of half widths
    assert!(!reaches(&world, &zombie, 1.59, 0.0));
    assert!(reaches(&world, &zombie, 1.61, 0.0));
    assert!(reaches(&world, &zombie, 2.84, 0.0));
    assert!(!reaches(&world, &zombie, 2.86, 0.0));
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn mounted_reach_spans_the_vehicle_width() -> TestResult {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let horse: Arc<dyn EntityBase> = Arc::new(Entity::new(
        world.clone(),
        Vector3::new(0.0, 64.0, 0.0),
        &EntityType::HORSE,
    ));
    let zombie = zombie(&world, 64.0);
    horse
        .get_entity()
        .add_passenger(horse.clone(), zombie.clone());
    puffkin_core::entity::position_rider(horse.as_ref(), zombie.as_ref());
    // Horse half width 0.6982422 + player 0.3 + reach
    assert!(reaches(&world, &zombie, 1.826, 0.0));
    assert!(!reaches(&world, &zombie, 1.827, 0.0));
    world.level.shutdown().await;
    Ok(())
}
