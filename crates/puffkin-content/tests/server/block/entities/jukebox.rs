use crate::test_support::world;
use puffkin_core::block::entities::jukebox::JukeboxBlockEntity;
use puffkin_core::entity::Entity;
use puffkin_data::entity::EntityType;
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_inventory::Inventory;
use puffkin_mobs::passive::allay::AllayEntity;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector2::Vector2;
use puffkin_util::math::vector3::Vector3;

#[tokio::test]
async fn removing_the_record_through_inventory_stops_allay_dancing()
-> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    world.level.loaded_chunks.insert(
        Vector2::new(0, 0),
        puffkin_world::chunk::ChunkData::empty_sync(0, 0),
    );
    let allay = AllayEntity::new(Entity::new(
        world.clone(),
        Vector3::new(1.5, 64.0, 0.5),
        &EntityType::ALLAY,
    ));
    world.add_entity_silent(allay.clone());
    let jukebox = JukeboxBlockEntity::new_in(&world, BlockPos::new(0, 64, 0));
    jukebox.set_stack(0, ItemStack::new(1, &Item::MUSIC_DISC_CAT));
    jukebox.tick_song_player(&world);
    assert!(allay.is_dancing());
    jukebox.remove_stack(0);
    assert!(!allay.is_dancing());
    world.level.shutdown().await;
    Ok(())
}
