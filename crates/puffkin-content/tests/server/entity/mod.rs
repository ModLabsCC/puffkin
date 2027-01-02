mod added_mobs;
mod ai;
mod bucketable;
mod cross_dimension_teleport_tests;
mod custom_container;
mod dimension_tests;
mod living;
mod mob;
mod passive;
mod player;
mod projectile;

use puffkin_core::entity::item::ItemEntity;
use puffkin_core::entity::{Entity, EntityBase, LEASH_RESTORE_TIMEOUT, item};
use puffkin_data::entity::EntityType;
use puffkin_nbt::compound::NbtCompound;
use puffkin_util::math::vector3::Vector3;
use std::sync::Arc;
use std::sync::atomic::Ordering::{self, Relaxed};

#[tokio::test]
async fn concurrent_leash_shearing_drops_one_lead_per_connection()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::test_support::world;
    use puffkin_mobs::passive::snow_golem::SnowGolemEntity;
    use std::sync::{Barrier, atomic::AtomicUsize};

    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let golem = SnowGolemEntity::new(Entity::new(
        world.clone(),
        Vector3::new(0.5, 64.0, 0.5),
        &EntityType::SNOW_GOLEM,
    ));
    let holder: Arc<dyn EntityBase> = SnowGolemEntity::new(Entity::new(
        world.clone(),
        Vector3::new(4.5, 64.0, 0.5),
        &EntityType::SNOW_GOLEM,
    ));
    let removals = AtomicUsize::new(0);
    for _ in 0..16 {
        golem.get_entity().attach_leash(&holder);
        let barrier = Barrier::new(8);
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    barrier.wait();
                    if golem.get_entity().drop_leash_from_shearing(None, None) {
                        removals.fetch_add(1, Ordering::Relaxed);
                    }
                });
            }
        });
    }
    assert_eq!(removals.load(Ordering::Relaxed), 16);
    let leads: usize = world
        .entities
        .load()
        .iter()
        .filter_map(|entity| entity.cast_any().downcast_ref::<item::ItemEntity>())
        .map(|item| {
            let stack = item
                .get_item_stack()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if stack.item == &puffkin_data::item::Item::LEAD {
                usize::from(stack.item_count)
            } else {
                0
            }
        })
        .sum();
    assert_eq!(leads, 16);
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn save_keeps_expired_leash_holder_until_the_leashee_ticks()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::test_support::world;
    use puffkin_data::item::Item;
    use puffkin_mobs::{mob::ghast::GhastEntity, passive::cow::CowEntity};

    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let pos = Vector3::new(0.5, 64.0, 0.5);
    let cow = CowEntity::new(Entity::new(world.clone(), pos, &EntityType::COW));
    let holder: Arc<dyn EntityBase> = GhastEntity::new(Entity::new(
        world.clone(),
        pos.add_raw(4.0, 0.0, 0.0),
        &EntityType::GHAST,
    ));
    let holder_uuid = holder.get_entity().entity_uuid;
    assert!(world.spawn_entity(holder.clone()));
    assert!(cow.get_entity().attach_leash(&holder));
    let save = |cow: &CowEntity| {
        let mut nbt = NbtCompound::new();
        EntityBase::write_nbt(cow, &mut nbt);
        nbt
    };
    let saved_holder = |nbt: &NbtCompound| nbt.get_compound("leash")?.get_uuid("UUID");
    let leads = || {
        world
            .entities
            .load()
            .iter()
            .filter_map(|entity| entity.cast_any().downcast_ref::<ItemEntity>())
            .map(|item| {
                let stack = item
                    .get_item_stack()
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if stack.item == &Item::LEAD {
                    usize::from(stack.item_count)
                } else {
                    0
                }
            })
            .sum::<usize>()
    };
    assert_eq!(saved_holder(&save(&cow)), Some(holder_uuid));

    world.remove_entity(holder.as_ref());
    drop(holder);
    // Reading the list applies the queued removal.
    world.entities.load();
    assert!(world.get_entity_by_uuid(holder_uuid).is_none());
    assert!(cow.get_entity().get_leash_holder().is_none());
    let saved = save(&cow);
    assert_eq!(saved_holder(&saved), Some(holder_uuid));
    assert_eq!(leads(), 0);

    cow.get_entity().tick_leash(cow.as_ref());
    assert!(!save(&cow).has("leash"));
    assert_eq!(leads(), 1);

    let reloaded = CowEntity::new(Entity::new(world.clone(), pos, &EntityType::COW));
    EntityBase::read_nbt_non_mut(reloaded.as_ref(), &saved);
    let reloaded_entity = reloaded.get_entity();
    reloaded_entity
        .tick_count
        .store(LEASH_RESTORE_TIMEOUT, Relaxed);
    reloaded_entity.tick_leash(reloaded.as_ref());
    assert_eq!(saved_holder(&save(&reloaded)), Some(holder_uuid));
    assert_eq!(leads(), 1);

    reloaded_entity.tick_count.fetch_add(1, Relaxed);
    reloaded_entity.tick_leash(reloaded.as_ref());
    assert!(!save(&reloaded).has("leash"));
    assert_eq!(leads(), 2);
    world.level.shutdown().await;
    Ok(())
}
