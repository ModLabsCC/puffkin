use crate::test_support;
use puffkin_core::block::entities::BlockEntity;
use puffkin_core::block::entities::beehive::BeehiveBlockEntity;
use puffkin_core::custom_container::{ContainerKind, SAVED_IN_ENTITY};
use puffkin_core::entity::Entity;
use puffkin_core::entity::mob::conversion::{ConversionParams, convert_to};
use puffkin_data::Block;
use puffkin_data::dimension::Dimension;
use puffkin_data::entity::EntityType;
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::screen::WindowType;
use puffkin_inventory::Inventory;
use puffkin_mobs::passive::{bee::BeeEntity, pig::PigEntity};
use puffkin_nbt::compound::NbtCompound;
use puffkin_util::math::position::BlockPos;
use puffkin_util::text::TextComponent;
use puffkin_world::chunk::ChunkData;
use puffkin_world::world::BlockFlags;
use std::sync::{Arc, PoisonError};

/// Both leave the world without dying, and something of them stays.
#[tokio::test]
async fn containers_outlive_a_mob_that_turns_into_another_one()
-> Result<(), Box<dyn std::error::Error>> {
    const KIND: &str = "example:pouch";
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let title = TextComponent::empty();
    let kind = ContainerKind::new(KIND.to_owned(), title, WindowType::Hopper, Vec::new())?;
    server.container_kinds.register("example", kind)?;
    let pos = BlockPos::new(8, 64, 8);
    let chunks = &world.level.loaded_chunks;
    chunks.insert(pos.chunk_position(), ChunkData::empty_sync(0, 0));
    let dropped = || {
        let entities = world.entities.load();
        let items = entities
            .iter()
            .filter_map(|entity| entity.get_item_entity());
        let counts = items.map(|item| {
            let stack = item.get_item_stack().lock();
            stack.unwrap_or_else(PoisonError::into_inner).item_count
        });
        counts.collect::<Vec<_>>()
    };

    let pig = PigEntity::new(Entity::new(
        world.clone(),
        pos.to_centered_f64(),
        &EntityType::PIG,
    ));
    world.spawn_entity(pig.clone());
    let container = world.place_container_on(pig.as_ref(), KIND)?;
    container.set_stack(0, ItemStack::new(5, &Item::GOLD_INGOT));
    let params = ConversionParams::single(false, false);
    let zombie = convert_to(pig.as_ref(), &EntityType::ZOMBIFIED_PIGLIN, params, |_| {});
    let zombie = zombie.ok_or("the pig did not turn")?;
    let moved = zombie.get_entity().get_custom_container();
    assert!(moved.is_some_and(|moved| Arc::ptr_eq(&moved, &container)));
    assert!(dropped().is_empty());
    world.remove_entity(zombie.as_ref());
    assert_eq!(dropped(), [5]);

    // The hive would keep the items as well.
    let hive = Block::BEEHIVE.default_state.id;
    world.set_block_state(&pos, hive, BlockFlags::NOTIFY_ALL);
    let hive = Arc::new(BeehiveBlockEntity::new(pos));
    let bee = BeeEntity::new(Entity::new(
        world.clone(),
        pos.up().to_centered_f64(),
        &EntityType::BEE,
    ));
    world.spawn_entity(bee.clone());
    let container = world.place_container_on(bee.as_ref(), KIND)?;
    container.set_stack(0, ItemStack::new(7, &Item::GOLD_INGOT));
    hive.add_occupant(&world, bee.as_ref());
    assert_eq!(hive.occupant_count(), 1);
    assert_eq!(dropped(), [5, 7]);
    let mut saved = NbtCompound::new();
    hive.write_nbt(&mut saved);
    assert!(!format!("{saved:?}").contains(SAVED_IN_ENTITY));

    server.shutdown().await;
    Ok(())
}
