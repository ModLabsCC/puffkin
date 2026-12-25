use crate::test_support::world;
use puffkin_core::entity::r#type::from_type;
use puffkin_data::data_component_impl::BucketEntityDataImpl;
use puffkin_data::entity::EntityType;
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_util::math::vector3::Vector3;
use std::sync::atomic::Ordering::Relaxed;
use uuid::Uuid;

#[tokio::test]
async fn fish_buckets_restore_only_bucketable_data() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let source = from_type(
        &EntityType::COD,
        Vector3::new(0.0, 64.0, 0.0),
        &world,
        Uuid::new_v4(),
    );
    let original = source.get_entity();
    original.fire_ticks.store(80, Relaxed);
    original.set_air_supply(19);
    original.set_silent(true);
    let mut bucket = ItemStack::new(1, &Item::COD_BUCKET);
    let source_bucketable = source
        .get_mob()
        .and_then(|mob| mob.as_bucketable())
        .ok_or("missing Bucketable")?;
    source_bucketable
        .get_mob_entity()
        .living_entity
        .set_health(1.5);
    source_bucketable.save_to_bucket_tag(&mut bucket);
    let data = bucket
        .get_data_component::<BucketEntityDataImpl>()
        .ok_or("missing bucket data")?;
    let mut tag = data.nbt.clone().ok_or("missing NBT")?;
    assert_eq!(tag.get_float("Health"), Some(1.5));
    assert_eq!(tag.get_bool("Silent"), Some(true));
    assert!(tag.get("Air").is_none() && tag.get("Fire").is_none() && tag.get("Pos").is_none());
    tag.put_short("Air", 2);
    tag.put_short("Fire", 100);
    tag.put_bool("PersistenceRequired", false);
    let restored = from_type(
        &EntityType::COD,
        Vector3::new(2.0, 64.0, 0.0),
        &world,
        Uuid::new_v4(),
    );
    let initial_fire = restored.get_entity().fire_ticks.load(Relaxed);
    let restored_bucketable = restored
        .get_mob()
        .and_then(|mob| mob.as_bucketable())
        .ok_or("missing restored Bucketable")?;
    restored_bucketable
        .get_mob_entity()
        .persistence_required
        .store(true, Relaxed);
    restored_bucketable.load_from_bucket_tag(&tag);
    assert!(restored.get_entity().is_silent());
    assert_eq!(
        restored_bucketable
            .get_mob_entity()
            .living_entity
            .health
            .load(),
        1.5
    );
    assert_eq!(restored.get_entity().fire_ticks.load(Relaxed), initial_fire);
    assert_eq!(
        restored.get_entity().air_supply.load(Relaxed),
        puffkin_core::entity::breath::MAX_AIR
    );
    assert!(
        restored_bucketable
            .get_mob_entity()
            .persistence_required
            .load(Relaxed)
    );
    world.level.shutdown().await;
    Ok(())
}
