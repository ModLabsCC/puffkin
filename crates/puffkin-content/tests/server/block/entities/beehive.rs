use puffkin_blocks::beehive::BeehiveBlock;
use puffkin_core::block::entities::BlockEntity;
use puffkin_core::block::entities::beehive::{BeehiveBlockEntity, MAX_HONEY_LEVEL};
use puffkin_core::entity::{Entity, EntityBase};
use puffkin_data::block_properties::BeeNestLikeProperties;
use puffkin_data::data_component_impl::BeesImpl;
use puffkin_data::entity::EntityType;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::{Block, BlockStateId, Enchantment};
use puffkin_mobs::passive::bee::BeeEntity;
use puffkin_nbt::compound::NbtCompound;
use puffkin_nbt::tag::NbtTag;
use puffkin_util::math::position::BlockPos;
use puffkin_world::world::BlockFlags;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering::Relaxed;

#[test]
fn failed_release_restores_over_capacity_nbt_in_order() {
    let mut saved = NbtCompound::new();
    let entries: Vec<_> = (0..4)
        .map(|ticks| {
            let mut entry = NbtCompound::new();
            entry.put_int("ticks_in_hive", ticks);
            NbtTag::Compound(entry)
        })
        .collect();
    saved.put_list("bees", entries.clone());
    let hive = BeehiveBlockEntity::from_nbt(&saved, BlockPos::new(0, 0, 0));
    assert!(!hive.is_full());
    let index = hive.claim_occupant(&entries[1]).unwrap();
    hive.restore_claimed_occupant(index, entries[1].clone());
    let mut restored = NbtCompound::new();
    hive.write_nbt(&mut restored);
    assert_eq!(restored.get_list("bees"), Some(entries.as_slice()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancelled_bee_spawn_keeps_nectar_without_adding_honey()
-> Result<(), Box<dyn std::error::Error>> {
    use puffkin_core::plugin::{
        BoxFuture, EventRwHandler,
        api::events::{EventPriority, entity::entity_spawn::EntitySpawnEvent},
    };
    use puffkin_core::server::Server;
    use puffkin_data::dimension::Dimension;

    struct Cancel(AtomicBool);
    impl EventRwHandler<EntitySpawnEvent> for Cancel {
        fn handle<'a>(
            &'a self,
            _: &'a Arc<Server>,
            event: &'a mut EntitySpawnEvent,
        ) -> BoxFuture<'a, ()> {
            event.cancelled = self.0.load(Relaxed);
            Box::pin(std::future::ready(()))
        }
    }

    let folder = tempfile::tempdir()?;
    let server = crate::test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let pos = BlockPos::new(104, 64, 104);
    let chunk = pos.chunk_position();
    world.level.loaded_chunks.insert(
        chunk,
        puffkin_world::chunk::ChunkData::empty_sync(chunk.x, chunk.y),
    );
    world.set_time_of_day(6000);
    let state = Block::BEE_NEST.default_state.id;
    world.set_block_state(&pos, state, BlockFlags::NOTIFY_ALL);
    let hive = Arc::new(BeehiveBlockEntity::new(pos));
    world.add_block_entity(hive.clone());
    let bee = BeeEntity::new(Entity::new(
        world.clone(),
        pos.to_centered_f64(),
        &EntityType::BEE,
    ));
    bee.set_has_nectar(true);
    world.spawn_entity(bee.clone());
    hive.add_occupant(&world, bee.as_ref());
    let player = server
        .spawn_simulated_player(
            &world,
            "Miner",
            pos.east().to_centered_f64(),
            puffkin_util::GameMode::Survival,
        )
        .await?;
    let cancel = Arc::new(Cancel(AtomicBool::new(true)));
    server
        .plugin_manager
        .register_blocking(cancel.clone(), EventPriority::Normal, None);
    for _ in 0..BeesImpl::MIN_OCCUPATION_TICKS_NECTAR + 3 {
        hive.tick(&world);
    }
    assert_eq!(hive.occupant_count(), 1);
    assert_eq!(world.get_block_state_id(&pos), state);
    let wither = puffkin_mobs::boss::wither::WitherEntity::new(Entity::new(
        world.clone(),
        pos.to_centered_f64(),
        &EntityType::WITHER,
    ));
    assert!(
        world
            .break_block_if_state(&pos, state, BlockFlags::NOTIFY_ALL, Some(wither.as_ref()))
            .is_none()
    );
    assert_eq!(world.get_block_state_id(&pos), state);
    assert_eq!(hive.occupant_count(), 1);
    assert!(
        world
            .mine_block(
                &pos,
                player.player(),
                BlockFlags::NOTIFY_ALL,
                ItemStack::EMPTY
            )
            .is_none()
    );
    assert_eq!(world.get_block_state_id(&pos), state);
    assert_eq!(hive.occupant_count(), 1);
    cancel.0.store(false, Relaxed);
    hive.tick(&world);
    assert!(hive.is_empty());
    assert!(BeeNestLikeProperties::from_state_id(world.get_block_state_id(&pos)).honey_level > 0);
    server.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn wither_break_releases_bees_without_an_explosion() -> Result<(), Box<dyn std::error::Error>>
{
    use puffkin_mobs::boss::wither::WitherEntity;

    let folder = tempfile::tempdir()?;
    let world = crate::test_support::world(&folder);
    let pos = BlockPos::new(8, 64, 8);
    world.level.loaded_chunks.insert(
        pos.chunk_position(),
        puffkin_world::chunk::ChunkData::empty_sync(0, 0),
    );
    let state = Block::BEEHIVE.default_state.id;
    world.set_block_state(&pos, state, BlockFlags::NOTIFY_ALL);
    let hive = Arc::new(BeehiveBlockEntity::new(pos));
    world.add_block_entity(hive.clone());
    let bee = BeeEntity::new(Entity::new(
        world.clone(),
        pos.to_centered_f64(),
        &EntityType::BEE,
    ));
    world.spawn_entity(bee.clone());
    hive.add_occupant(&world, bee.as_ref());
    assert_eq!(hive.occupant_count(), 1);
    // An invalid occupant is ignored and must not make the hive indestructible.
    let mut data = NbtCompound::new();
    data.put_string("id", "minecraft:pig".to_string());
    let mut entry = NbtCompound::new();
    entry.put_compound("entity_data", data);
    hive.bees.lock().unwrap().push(NbtTag::Compound(entry));
    let wither = WitherEntity::new(Entity::new(
        world.clone(),
        pos.to_centered_f64(),
        &EntityType::WITHER,
    ));
    assert!(
        world
            .break_block_if_state(&pos, state, BlockFlags::NOTIFY_ALL, Some(wither.as_ref()))
            .is_some()
    );
    assert_eq!(world.get_block_state_id(&pos), BlockStateId::AIR);
    assert!(
        world
            .entities
            .load()
            .iter()
            .any(|e| e.get_entity().entity_type == &EntityType::BEE)
    );
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn nectar_occupant_waits_for_an_open_exit() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let world = crate::test_support::world(&folder);
    let pos = BlockPos::new(8, 64, 8);
    let flower = pos.up();
    world.level.loaded_chunks.insert(
        pos.chunk_position(),
        puffkin_world::chunk::ChunkData::empty_sync(0, 0),
    );
    world.set_time_of_day(6000);
    let mut props = BeeNestLikeProperties::default(&Block::BEEHIVE);
    props.honey_level = MAX_HONEY_LEVEL - 1;
    let state = props.to_state_id(&Block::BEEHIVE);
    world.set_block_state(&pos, state, BlockFlags::NOTIFY_ALL);
    let exit = pos.offset(props.facing.to_offset());
    world.set_block_state(&exit, Block::STONE.default_state.id, BlockFlags::NOTIFY_ALL);
    let hive = BeehiveBlockEntity::new(pos);
    let bee = BeeEntity::new(Entity::new(
        world.clone(),
        pos.to_centered_f64(),
        &EntityType::BEE,
    ));
    bee.set_has_nectar(true);
    bee.set_saved_flower_pos(flower);
    world.spawn_entity(bee.clone());
    hive.add_occupant(&world, bee.as_ref());

    assert!(world.get_entity_by_id(bee.get_entity().entity_id).is_none());
    let mut saved = NbtCompound::new();
    hive.write_nbt(&mut saved);
    let Some(NbtTag::Compound(mut occupant)) = saved
        .get_list("bees")
        .and_then(|bees| bees.first())
        .cloned()
    else {
        return Err("hive did not save the bee".into());
    };
    assert_eq!(occupant.get_int("min_ticks_in_hive"), Some(2400));
    occupant.put_int("ticks_in_hive", 2401);
    saved.put_list("bees", vec![NbtTag::Compound(occupant)]);
    let hive = Arc::new(BeehiveBlockEntity::from_nbt(&saved, pos));
    world.add_block_entity(hive.clone());
    hive.tick(&world);
    assert!(!hive.is_empty());
    assert_eq!(world.get_block_state_id(&pos), state);

    world.set_block_state(&exit, BlockStateId::AIR, BlockFlags::NOTIFY_ALL);
    hive.tick(&world);
    assert!(hive.is_empty());
    assert_eq!(
        BeeNestLikeProperties::from_state_id(world.get_block_state_id(&pos)).honey_level,
        5
    );
    let bounds = puffkin_util::math::boundingbox::BoundingBox::new(
        pos.to_f64().add_raw(-2.0, -2.0, -2.0),
        pos.to_f64().add_raw(3.0, 3.0, 3.0),
    );
    let released = world.get_entities_at_box(&bounds);
    let [released] = released.as_slice() else {
        return Err("expected one released bee".into());
    };
    let released = released
        .cast_any()
        .downcast_ref::<BeeEntity>()
        .ok_or("expected a bee")?;
    assert_eq!(released.saved_flower_pos(), Some(flower));
    assert!(!released.has_nectar());
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn loot_components_require_silk_touch_and_pick_strips_bees_tag()
-> Result<(), Box<dyn std::error::Error>> {
    use puffkin_core::plugin::{
        BoxFuture, EventRwHandler,
        api::events::{EventPriority, block::block_drop_item::BlockDropItemEvent},
    };
    use puffkin_core::server::Server;
    use puffkin_data::dimension::Dimension;

    struct ReplaceHive;
    impl EventRwHandler<BlockDropItemEvent> for ReplaceHive {
        fn handle<'a>(
            &'a self,
            _: &'a Arc<Server>,
            event: &'a mut BlockDropItemEvent,
        ) -> BoxFuture<'a, ()> {
            event
                .world
                .add_block_entity(Arc::new(BeehiveBlockEntity::new(event.block_pos)));
            Box::pin(std::future::ready(()))
        }
    }

    let folder = tempfile::tempdir()?;
    let server = crate::test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let pos = BlockPos::new(4, 64, 4);
    let flower = pos.up();
    world.level.loaded_chunks.insert(
        pos.chunk_position(),
        puffkin_world::chunk::ChunkData::empty_sync(0, 0),
    );
    world.set_block_state(
        &pos,
        Block::BEEHIVE.default_state.id,
        BlockFlags::NOTIFY_ALL,
    );
    let hive = Arc::new(BeehiveBlockEntity::new(pos));
    world.add_block_entity(hive.clone());
    let bee = BeeEntity::new(Entity::new(
        world.clone(),
        pos.to_centered_f64(),
        &EntityType::BEE,
    ));
    bee.set_saved_flower_pos(flower);
    world.spawn_entity(bee.clone());
    hive.add_occupant(&world, bee.as_ref());

    let mut plain_drop = ItemStack::new(1, &puffkin_data::item::Item::BEEHIVE);
    hive.collect_loot_components(&mut plain_drop, Some(ItemStack::EMPTY));
    assert!(
        plain_drop
            .get_data_component::<BeesImpl>()
            .is_none_or(|b| b.bees.is_empty())
    );

    let mut silk_tool = ItemStack::new(1, &puffkin_data::item::Item::DIAMOND_AXE);
    silk_tool.enchant(&Enchantment::SILK_TOUCH, 1);
    server
        .plugin_manager
        .register_blocking(Arc::new(ReplaceHive), EventPriority::Normal, None);
    let drops = puffkin_core::block::finish_loot(
        &world,
        &Block::BEEHIVE,
        &pos,
        Some(&silk_tool),
        vec![plain_drop],
        None,
    );
    let silk_drop = drops.first().ok_or("missing hive drop")?;
    assert_eq!(
        silk_drop
            .get_data_component::<BeesImpl>()
            .map(|b| b.bees.len()),
        Some(1)
    );

    let mut pick_nbt = NbtCompound::new();
    hive.write_nbt(&mut pick_nbt);
    hive.remove_components_from_tag(&mut pick_nbt);
    assert!(pick_nbt.get_list("bees").is_none());
    assert!(pick_nbt.get_int_array("flower_pos").is_some());

    server.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn generated_nest_preserves_initial_bee_timers() -> Result<(), Box<dyn std::error::Error>> {
    use puffkin_core::world::{WorldPortal, generation_cache::WorldGenerationCache};
    use puffkin_util::random::{RandomGenerator, legacy_rand::LegacyRand};
    use puffkin_world::generation::feature::features::tree::decorator::{
        DecoratorContext, beehive::BeehiveTreeDecorator,
    };

    let folder = tempfile::tempdir()?;
    let world = crate::test_support::world(&folder);
    let log = BlockPos::new(8, 64, 8);
    world.level.loaded_chunks.insert(
        log.chunk_position(),
        puffkin_world::chunk::ChunkData::empty_sync(0, 0),
    );
    let mut cache = WorldGenerationCache::new(world.clone(), &log);
    let portal = WorldPortal(world.clone());
    let mut random = RandomGenerator::Legacy(LegacyRand::from_seed(42));
    let logs = [log, log.up()];
    let leaves = [log.up().up()];
    let mut context = DecoratorContext::new(&mut cache, &portal, &mut random, &logs, &leaves, &[]);
    BeehiveTreeDecorator { probability: 1.0 }.place(&mut context);
    let decorations = context.decorations;
    cache.apply();
    let pos = decorations.first().ok_or("missing generated nest")?;
    let nest = world.get_block_entity(pos).ok_or("missing hive entity")?;
    let mut saved = NbtCompound::new();
    nest.write_nbt(&mut saved);
    let bees = saved.get_list("bees").ok_or("missing occupants")?;
    assert_eq!(bees.len(), 2);
    for (bee, ticks) in bees.iter().zip([364, 366]) {
        let entry = bee.extract_compound().ok_or("missing occupant data")?;
        assert_eq!(entry.get_int("ticks_in_hive"), Some(ticks));
        assert_eq!(entry.get_int("min_ticks_in_hive"), Some(600));
        assert_eq!(
            entry
                .get_compound("entity_data")
                .and_then(|data| data.get_string("id")),
            Some("minecraft:bee")
        );
    }
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn fire_neighbor_releases_occupants_immediately() -> Result<(), Box<dyn std::error::Error>> {
    use puffkin_core::block::{BlockBehaviour, GetStateForNeighborUpdateArgs};

    let folder = tempfile::tempdir()?;
    let world = crate::test_support::world(&folder);
    let pos = BlockPos::new(6, 64, 6);
    world.level.loaded_chunks.insert(
        pos.chunk_position(),
        puffkin_world::chunk::ChunkData::empty_sync(0, 0),
    );
    let state = Block::BEEHIVE.default_state.id;
    world.set_block_state(&pos, state, BlockFlags::NOTIFY_ALL);
    let hive = Arc::new(BeehiveBlockEntity::new(pos));
    world.add_block_entity(hive.clone());
    let bee = BeeEntity::new(Entity::new(
        world.clone(),
        pos.to_centered_f64(),
        &EntityType::BEE,
    ));
    world.spawn_entity(bee.clone());
    hive.add_occupant(&world, bee.as_ref());
    assert_eq!(hive.occupant_count(), 1);

    let mut saved = NbtCompound::new();
    hive.write_nbt(&mut saved);
    let neighbor = pos.north();
    BeehiveBlock.get_state_for_neighbor_update(GetStateForNeighborUpdateArgs {
        level: &*world,
        world: Some(&world),
        block: &Block::BEEHIVE,
        state_id: state,
        position: &pos,
        direction: puffkin_data::BlockDirection::North,
        neighbor_position: &neighbor,
        neighbor_state_id: Block::FIRE.default_state.id,
    });
    assert!(hive.is_empty());

    let diagonal = pos.north().east().up();
    world.set_block_state(
        &diagonal.down(),
        Block::STONE.default_state.id,
        BlockFlags::UPDATE_KNOWN_SHAPE,
    );
    world.set_block_state(
        &diagonal,
        Block::FIRE.default_state.id,
        BlockFlags::UPDATE_KNOWN_SHAPE,
    );
    assert_eq!(world.load_block_entity_nbt(pos, &saved), Some(true));
    let reloaded = world
        .get_block_entity(&pos)
        .ok_or("missing reloaded hive")?;
    let mut after = NbtCompound::new();
    reloaded.write_nbt(&mut after);
    assert_eq!(after.get_list("bees"), Some([].as_slice()));

    world.level.shutdown().await;
    Ok(())
}
