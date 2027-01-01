use crate::test_support;
use puffkin_blocks::redstone::sculk_sensor::SculkSensorBlock;
use puffkin_core::block::common::sculk_sensor;
use puffkin_core::block::entities::BlockEntity;
use puffkin_core::block::entities::sculk_sensor::Sensor;
use puffkin_core::block::{BlockBehaviour, GetComparatorOutputArgs};
use puffkin_core::entity::decoration::armor_stand::ArmorStandEntity;
use puffkin_core::entity::decoration::painting::PaintingEntity;
use puffkin_core::entity::projectile::arrow::ArrowEntity;
use puffkin_core::entity::projectile::snowball::SnowballEntity;
use puffkin_core::entity::projectile::{HitSurface, ProjectileHit, hit_target_or_deflect_self};
use puffkin_core::entity::{Entity, EntityBase};
use puffkin_core::plugin::api::events::EventPriority;
use puffkin_core::plugin::api::events::block::block_physics::BlockPhysicsEvent;
use puffkin_core::plugin::api::events::block::block_place::BlockPlaceEvent;
use puffkin_core::plugin::api::events::world::generic_game::GenericGameEvent;
use puffkin_core::plugin::{BoxFuture, EventRwHandler};
use puffkin_core::server::Server;
use puffkin_core::world::World;
use puffkin_core::world::game_event::GameEventContext;
use puffkin_core::world::vibration::{VibrationData, VibrationInfo, last_damaging_entity};
use puffkin_data::block_properties::{
    CalibratedSculkSensorLikeProperties, HorizontalFacing, SculkSensorLikeProperties,
    SculkSensorPhase, SculkShriekerLikeProperties,
};
use puffkin_data::damage::DamageType;
use puffkin_data::dimension::Dimension;
use puffkin_data::entity::EntityType;
use puffkin_data::game_event::GameEvent;
use puffkin_data::{Block, BlockDirection, BlockId};
use puffkin_mobs::passive::cow::CowEntity;
use puffkin_nbt::compound::NbtCompound;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector2::Vector2;
use puffkin_util::math::vector3::Vector3;
use puffkin_world::chunk::ChunkData;
use puffkin_world::chunk::io::Dirtiable;
use puffkin_world::level::ChunkSaveHook;
use puffkin_world::world::BlockFlags;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

fn load_chunks(world: &Arc<World>) {
    for x in -1..=1 {
        for z in -1..=1 {
            world
                .level
                .loaded_chunks
                .insert(Vector2::new(x, z), ChunkData::empty_sync(x, z));
            test_support::load_entities(world, Vector2::new(x, z));
        }
    }
    *world
        .active_chunks
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Arc::new(
        (-1..=1)
            .flat_map(|x| (-1..=1).map(move |z| Vector2::new(x, z)))
            .collect(),
    );
}

fn selected_event(nbt: &NbtCompound) -> Option<&NbtCompound> {
    nbt.get_compound("listener")?
        .get_compound("selector")?
        .get_compound("event")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn both_sensors_ignore_carpet_placement_but_hear_stone()
-> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    load_chunks(&world);
    let pos = BlockPos::new(8, 64, 8);
    for block in [&Block::SCULK_SENSOR, &Block::CALIBRATED_SCULK_SENSOR] {
        world.set_block_state(&pos, block.default_state.id, BlockFlags::NOTIFY_ALL);
        for (placed, heard) in [(&Block::WHITE_CARPET, false), (&Block::STONE, true)] {
            world.emit_game_event_with_context(
                GameEvent::BlockPlace.name(),
                pos.up().to_centered_f64(),
                &GameEventContext::new(None, Some(placed.default_state)),
            );
            let saved = world.get_block_entity_nbt(&pos).ok_or("missing sensor")?;
            assert_eq!(selected_event(&saved).is_some(), heard);
        }
        world.tick(&server);
        let state = world.get_block_state_id(&pos);
        let phase = if block.id == BlockId::SCULK_SENSOR {
            SculkSensorLikeProperties::from_state_id(state).sculk_sensor_phase
        } else {
            CalibratedSculkSensorLikeProperties::from_state_id(state).sculk_sensor_phase
        };
        assert_eq!(phase, SculkSensorPhase::Active);
    }
    server.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sculk_sensor_relays_block_break_to_shrieker() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    load_chunks(&world);
    let (player, _peer) = test_support::java_sound_recipient(&server, &world, "SensorMiner")?;
    // A random world spawn can put the fixture in the protected area.
    player
        .permission_lvl
        .store(puffkin_util::permission::PermissionLvl::Four);
    let sensor = BlockPos::new(4, 64, 4);
    let source = BlockPos::new(8, 64, 4);
    let shrieker = BlockPos::new(4, 64, 8);
    player.get_entity().set_pos(Vector3::new(9.5, 64.0, 4.5));
    for (pos, block) in [
        (sensor, &Block::SCULK_SENSOR),
        (shrieker, &Block::SCULK_SHRIEKER),
        (source, &Block::STONE),
    ] {
        world.set_block_state(&pos, block.default_state.id, BlockFlags::NOTIFY_ALL);
    }
    let shrieking = || {
        SculkShriekerLikeProperties::from_state_id(world.get_block_state_id(&shrieker)).shrieking
    };
    let props = || SculkSensorLikeProperties::from_state_id(world.get_block_state_id(&sensor));
    assert_eq!(props().sculk_sensor_phase, SculkSensorPhase::Inactive);
    assert!(!shrieking());
    // A clean unload must let the very next event wake the saved listeners.
    let chunk = world
        .level
        .read_chunk_sync(&sensor.chunk_position(), Arc::clone)
        .ok_or("missing sensor chunk")?;
    world.before_chunk_save(&chunk, false);
    chunk.mark_dirty(false);
    world.emit_game_event(GameEvent::Shriek.name(), source.to_centered_f64());
    world.before_chunk_save(&chunk, true);
    assert!(world.get_live_block_entity(&sensor).is_none());
    assert!(player.break_block(&world, &source));
    assert!(world.get_live_block_entity(&sensor).is_some());
    let start = world.get_world_age();
    for elapsed in 1..=44 {
        world.tick(&server);
        assert_eq!(world.get_world_age(), start + elapsed);
        if matches!(elapsed, 1 | 6 | 40) {
            world
                .level
                .read_chunk_sync(&sensor.chunk_position(), |chunk| {
                    world.before_chunk_save(chunk, true);
                })
                .ok_or("missing loaded chunk")?;
            for pos in [sensor, shrieker] {
                assert!(world.get_live_block_entity(&pos).is_none());
                world
                    .get_block_entity(&pos)
                    .ok_or("lost block entity on reload")?;
            }
        }
        let phase = match elapsed {
            4..=33 => SculkSensorPhase::Active,
            34..=43 => SculkSensorPhase::Cooldown,
            _ => SculkSensorPhase::Inactive,
        };
        assert_eq!(props().sculk_sensor_phase, phase, "tick {elapsed}");
        assert_eq!(
            props().power,
            if phase == SculkSensorPhase::Active {
                8
            } else {
                0
            }
        );
        if elapsed == 4 {
            assert_eq!(
                SculkSensorBlock.get_comparator_output(GetComparatorOutputArgs {
                    world: &world,
                    block: &Block::SCULK_SENSOR,
                    state: world.get_block_state(&sensor),
                    position: &sensor,
                    direction: BlockDirection::South
                }),
                Some(12)
            );
        }
        assert_eq!(shrieking(), elapsed >= 8, "shrieker tick {elapsed}");
    }
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn calibrated_sculk_sensor_filters_before_selection() -> Result<(), Box<dyn std::error::Error>>
{
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    load_chunks(&world);
    let pos = BlockPos::new(2, 64, 2);
    let input = BlockPos::new(2, 64, 3);
    let block = &Block::CALIBRATED_SCULK_SENSOR;
    let mut props = CalibratedSculkSensorLikeProperties::default(block);
    props.facing = HorizontalFacing::North;
    world.set_block_state(&pos, props.to_state_id(block), BlockFlags::NOTIFY_ALL);
    world.set_block_state(
        &input,
        Block::REDSTONE_BLOCK.default_state.id,
        BlockFlags::NOTIFY_ALL,
    );
    world.emit_game_event(GameEvent::Step.name(), Vector3::new(3.5, 64.5, 2.5));
    world.emit_game_event(GameEvent::Explode.name(), Vector3::new(14.5, 64.5, 2.5));
    let saved = world.get_block_entity_nbt(&pos).ok_or("missing sensor")?;
    let selector = saved
        .get_compound("listener")
        .and_then(|n| n.get_compound("selector"))
        .ok_or("missing selector")?;
    assert_eq!(
        selector
            .get_compound("event")
            .and_then(|n| n.get_string("game_event")),
        Some("minecraft:explode")
    );
    world.add_block_entity(Arc::new(Sensor::<true>::from_nbt(&saved, pos)));
    let start = world.get_world_age();
    for elapsed in 1..=22 {
        world.tick(&server);
        assert_eq!(world.get_world_age(), start + elapsed);
        if elapsed == 1 {
            let detector = &Block::DAYLIGHT_DETECTOR;
            let mut signal =
                puffkin_data::block_properties::DaylightDetectorLikeProperties::default(detector);
            signal.power = 7;
            world.set_block_state(&input, signal.to_state_id(detector), BlockFlags::NOTIFY_ALL);
        }
        if elapsed == 11 {
            assert!(!sculk_sensor::can_receive(
                &world,
                &pos,
                world.get_block_state_id(&pos),
                15
            ));
            assert!(sculk_sensor::can_receive(
                &world,
                &pos,
                world.get_block_state_id(&pos),
                7
            ));
        }
        let state =
            CalibratedSculkSensorLikeProperties::from_state_id(world.get_block_state_id(&pos));
        assert_eq!(
            state.power,
            if (12..22).contains(&elapsed) { 4 } else { 0 },
            "tick {elapsed}"
        );
    }
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sculk_sensor_retains_projectile_until_click() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    load_chunks(&world);
    let (player, _peer) = test_support::java_sound_recipient(&server, &world, "SensorThrower")?;
    let pos = BlockPos::new(4, 64, 4);
    let shrieker = BlockPos::new(4, 64, 7);
    let origin = Vector3::new(6.5, 64.5, 4.5);
    player.get_entity().set_pos(Vector3::new(10.5, 64.0, 4.5));
    world.set_block_state(
        &pos,
        Block::SCULK_SENSOR.default_state.id,
        BlockFlags::NOTIFY_ALL,
    );
    world.set_block_state(
        &shrieker,
        Block::SCULK_SHRIEKER.default_state.id,
        BlockFlags::NOTIFY_ALL,
    );
    let projectile = Arc::new(ArrowEntity::new(
        Entity::new(world.clone(), origin, &EntityType::ARROW),
        Some(player.get_entity()),
    ));
    world.spawn_entity(projectile.clone());
    let owner = projectile
        .get_projectile_owner()
        .ok_or("missing projectile owner")?;
    owner.set_uuid(Some(uuid::Uuid::new_v4()));
    let unresolved = VibrationInfo::from_context(
        GameEvent::ProjectileLand,
        origin,
        pos.to_centered_f64(),
        &GameEventContext::new(Some(projectile.as_ref()), None),
    );
    let reload_owner = |info| {
        let data = VibrationData {
            current: Some(info),
            ..VibrationData::default()
        };
        VibrationData::read_nbt(&data.write_nbt())
            .current
            .and_then(|event| event.projectile_owner)
    };
    owner.set_uuid(Some(player.get_entity().entity_uuid));
    assert_eq!(reload_owner(unresolved), None);
    let resolved = VibrationInfo::from_context(
        GameEvent::ProjectileLand,
        origin,
        pos.to_centered_f64(),
        &GameEventContext::new(Some(projectile.as_ref()), None),
    );
    assert_eq!(
        reload_owner(resolved),
        Some(player.get_entity().entity_uuid)
    );
    let id = projectile.get_entity().entity_uuid;
    projectile
        .get_entity()
        .set_velocity(Vector3::new(-1.0, 0.0, 0.0));
    hit_target_or_deflect_self(
        projectile.as_ref(),
        ProjectileHit::Entity {
            entity: CowEntity::new(Entity::new(world.clone(), origin, &EntityType::COW)),
            hit_pos: origin,
            normal: Vector3::new(1.0, 0.0, 0.0),
        },
        &server,
    );
    assert!(world.get_entity_by_uuid(id).is_none());
    let start = world.get_world_age();
    for elapsed in 1..=5 {
        world.tick(&server);
        assert_eq!(world.get_world_age(), start + elapsed);
        if elapsed == 2 {
            let saved = world
                .get_block_entity_nbt(&shrieker)
                .ok_or("missing shrieker")?;
            let event = selected_event(&saved).ok_or("click not admitted")?;
            assert_eq!(event.get_uuid("source"), Some(id));
            assert_eq!(
                event.get_uuid("projectile_owner"),
                Some(player.get_entity().entity_uuid)
            );
        }
    }
    assert!(
        SculkShriekerLikeProperties::from_state_id(world.get_block_state_id(&shrieker)).shrieking
    );
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn sculk_sensor_filters_projectile_land_on_carpet() -> Result<(), Box<dyn std::error::Error>>
{
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    load_chunks(&world);
    let sensor = BlockPos::new(4, 64, 4);
    let pos = sensor.east();
    world.set_block_state(
        &sensor,
        Block::SCULK_SENSOR.default_state.id,
        BlockFlags::NOTIFY_ALL,
    );
    world.set_block_state(
        &pos.down(),
        Block::STONE.default_state.id,
        BlockFlags::NOTIFY_ALL,
    );
    for block in [&Block::WHITE_CARPET, &Block::STONE] {
        world.set_block_state(&pos, block.default_state.id, BlockFlags::NOTIFY_ALL);
        let hit_pos = pos.to_centered_f64();
        let snowball =
            SnowballEntity::new(Entity::new(world.clone(), hit_pos, &EntityType::SNOWBALL));
        hit_target_or_deflect_self(
            &snowball,
            ProjectileHit::Block {
                pos,
                face: BlockDirection::Up,
                hit_pos,
                normal: Vector3::new(0.0, 1.0, 0.0),
                surface: HitSurface::Block,
            },
            &server,
        );
        let saved = world
            .get_block_entity_nbt(&sensor)
            .ok_or("missing sensor")?;
        assert_eq!(selected_event(&saved).is_some(), block == &Block::STONE);
    }
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sculk_sensor_filters_steps_on_wool_and_selects_landing()
-> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    load_chunks(&world);
    let (player, _peer) = test_support::java_sound_recipient(&server, &world, "SensorWalker")?;
    let sensor = BlockPos::new(4, 65, 4);
    let floor = BlockPos::new(7, 64, 4);
    world.set_block_state(
        &sensor,
        Block::SCULK_SENSOR.default_state.id,
        BlockFlags::NOTIFY_ALL,
    );
    let entity = player.get_entity();
    entity.set_pos(Vector3::new(7.5, 65.0, 4.5));
    entity.on_ground.store(true, Ordering::Relaxed);
    let candidate = || {
        world.get_block_entity_nbt(&sensor).and_then(|nbt| {
            nbt.get_compound("listener")?
                .get_compound("selector")?
                .get_compound("event")?
                .get_string("game_event")
                .map(str::to_owned)
        })
    };
    let walk = || entity.emit_client_movement(player.as_ref(), Vector3::new(2.0, 0.0, 0.0));
    world.set_block_state(
        &floor,
        Block::WHITE_WOOL.default_state.id,
        BlockFlags::NOTIFY_ALL,
    );
    walk();
    assert!(entity.next_step.load() > 1.0);
    assert!(candidate().is_none());
    world.set_block_state(
        &floor,
        Block::STONE.default_state.id,
        BlockFlags::NOTIFY_ALL,
    );
    walk();
    assert_eq!(candidate().as_deref(), Some("minecraft:step"));
    world.set_block_state(
        &floor.add(1, 0, 0),
        Block::LADDER.default_state.id,
        BlockFlags::FORCE_STATE,
    );
    player.do_check_fall_damage(Vector3::new(0.0, -0.5, 0.0), true);
    assert_eq!(candidate().as_deref(), Some("minecraft:hit_ground"));
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sculk_sensor_checks_the_block_supporting_a_rail() -> Result<(), Box<dyn std::error::Error>>
{
    use puffkin_core::item::ItemBehaviour;
    use puffkin_data::{item::Item, item_stack::ItemStack};
    use puffkin_items::minecart::MinecartItem;
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    load_chunks(&world);
    let (player, _peer) = test_support::java_sound_recipient(&server, &world, "RailTester")?;
    let sensor = BlockPos::new(4, 65, 4);
    world.set_block_state(
        &sensor,
        Block::SCULK_SENSOR.default_state.id,
        BlockFlags::NOTIFY_ALL,
    );
    for (z, support) in [(4, &Block::WHITE_WOOL), (6, &Block::STONE)] {
        let rail = BlockPos::new(7, 65, z);
        world.set_block_state(
            &rail.down(),
            support.default_state.id,
            BlockFlags::NOTIFY_ALL,
        );
        world.set_block_state(&rail, Block::RAIL.default_state.id, BlockFlags::NOTIFY_ALL);
        let mut cart = ItemStack::new(1, &Item::MINECART);
        let result = MinecartItem.use_on_block(
            &mut cart,
            &player,
            rail,
            BlockDirection::Up,
            Vector3::new(0.5, 0.0, 0.5),
            &Block::RAIL,
            &server,
        );
        assert!(matches!(
            result,
            puffkin_core::block::registry::BlockActionResult::Success
        ));
        let saved = world
            .get_block_entity_nbt(&sensor)
            .ok_or("missing sensor")?;
        assert_eq!(
            selected_event(&saved).and_then(|event| event.get_string("game_event")),
            (support == &Block::STONE).then_some("minecraft:entity_place")
        );
    }
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sculk_sensor_ignores_rejected_frame_damage() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    load_chunks(&world);
    let (player, _peer) = test_support::java_sound_recipient(&server, &world, "SensorArtist")?;
    player.get_entity().set_pos(Vector3::new(9.5, 64.0, 4.5));
    let sensor = BlockPos::new(4, 64, 4);
    let origin = Vector3::new(6.5, 64.5, 4.5);
    world.set_block_state(
        &sensor,
        Block::SCULK_SENSOR.default_state.id,
        BlockFlags::NOTIFY_ALL,
    );
    let direct = SnowballEntity::new_shot(
        Entity::new(world.clone(), origin, &EntityType::SNOWBALL),
        player.get_entity(),
    );
    let frame = Arc::new(
        puffkin_core::entity::decoration::item_frame::ItemFrameEntity::new(Entity::new(
            world.clone(),
            origin,
            &EntityType::ITEM_FRAME,
        )),
    );
    world.spawn_entity(frame.clone());
    frame
        .get_entity()
        .invulnerable
        .store(true, Ordering::Relaxed);
    let hit = frame.damage_with_context(
        frame.as_ref(),
        1.0,
        DamageType::THROWN,
        None,
        Some(&direct),
        Some(player.as_ref()),
    );
    assert!(!hit);
    assert!(!frame.get_entity().is_removed());
    assert!(
        world
            .get_block_entity_nbt(&sensor)
            .unwrap()
            .get_compound("listener")
            .unwrap()
            .get_compound("selector")
            .unwrap()
            .get_compound("event")
            .is_none()
    );
    world.remove_entity(frame.as_ref());
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sculk_sensor_preserves_destroyed_decoration_and_cause()
-> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    load_chunks(&world);
    let (player, _peer) = test_support::java_sound_recipient(&server, &world, "SensorArtist")?;
    player.get_entity().set_pos(Vector3::new(9.5, 64.0, 4.5));
    let sensor = BlockPos::new(4, 64, 4);
    let shrieker = BlockPos::new(4, 64, 7);
    let origin = Vector3::new(6.5, 64.5, 4.5);
    world.set_block_state(
        &sensor,
        Block::SCULK_SENSOR.default_state.id,
        BlockFlags::NOTIFY_ALL,
    );
    world.set_block_state(
        &shrieker,
        Block::SCULK_SHRIEKER.default_state.id,
        BlockFlags::NOTIFY_ALL,
    );
    let direct = SnowballEntity::new_shot(
        Entity::new(world.clone(), origin, &EntityType::SNOWBALL),
        player.get_entity(),
    );
    let painting: Arc<dyn EntityBase> = Arc::new(PaintingEntity::new(Entity::new(
        world.clone(),
        origin,
        &EntityType::PAINTING,
    )));
    world.spawn_entity(painting.clone());
    assert!(painting.damage_with_context(
        painting.as_ref(),
        1.0,
        DamageType::THROWN,
        None,
        Some(&direct),
        Some(player.as_ref())
    ));
    assert!(painting.get_entity().is_removed());
    let start = world.get_world_age();
    for elapsed in 1..=5 {
        world.tick(&server);
        assert_eq!(world.get_world_age(), start + elapsed);
        if elapsed == 2 {
            let saved = world
                .get_block_entity_nbt(&shrieker)
                .ok_or("missing shrieker")?;
            let event = selected_event(&saved).ok_or("missing decoration click")?;
            let original = painting.get_entity().entity_uuid;
            assert_eq!(event.get_uuid("source"), Some(original));
            assert_eq!(event.get_uuid("projectile_owner"), None);
        }
    }
    assert!(
        SculkShriekerLikeProperties::from_state_id(world.get_block_state_id(&shrieker)).shrieking
    );
    let stand: Arc<dyn EntityBase> = Arc::new(ArmorStandEntity::new(Entity::new(
        world.clone(),
        origin,
        &EntityType::ARMOR_STAND,
    )));
    world.spawn_entity(stand.clone());
    let killed = world.get_world_age();
    stand.damage_with_context(
        stand.as_ref(),
        1.0,
        DamageType::EXPLOSION,
        None,
        Some(&direct),
        Some(player.as_ref()),
    );
    assert!(stand.get_entity().is_removed());
    for (elapsed, expected) in [
        (40, player.get_entity().entity_uuid),
        (41, stand.get_entity().entity_uuid),
    ] {
        world
            .level_time
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .world_age = killed + elapsed;
        assert_eq!(
            last_damaging_entity(&stand).map(|e| e.get_entity().entity_uuid),
            Some(expected)
        );
        assert_eq!(
            last_damaging_entity(&painting).map(|e| e.get_entity().entity_uuid),
            Some(player.get_entity().entity_uuid)
        );
    }
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sculk_sensor_self_damage_does_not_retain_the_victim()
-> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    load_chunks(&world);
    let origin = Vector3::new(6.5, 64.5, 4.5);
    let victim = Arc::new(PaintingEntity::new(Entity::new(
        world.clone(),
        origin,
        &EntityType::PAINTING,
    )));
    world.spawn_entity(victim.clone());
    assert!(victim.damage_with_context(
        victim.as_ref(),
        1.0,
        DamageType::GENERIC,
        None,
        Some(victim.as_ref()),
        Some(victim.as_ref())
    ));
    let removed = Arc::downgrade(&victim);
    drop(victim);
    // Reading the list applies the queued removal.
    world.entities.load();
    assert!(
        removed.upgrade().is_none(),
        "self-damage retained its victim"
    );
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sculk_sensor_retains_direct_step_and_waits_for_neighbors()
-> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    load_chunks(&world);
    let (player, _peer) = test_support::java_sound_recipient(&server, &world, "SensorWalker")?;
    let pos = BlockPos::new(4, 64, 4);
    let block = &Block::SCULK_SENSOR;
    world.set_block_state(&pos, block.default_state.id, BlockFlags::NOTIFY_ALL);
    player.get_entity().set_pos(Vector3::new(4.5, 64.5, 4.5));
    world.emit_game_event(GameEvent::BlockPlace.name(), Vector3::new(6.5, 64.5, 4.5));
    world.tick(&server);
    SculkSensorBlock.on_entity_step(puffkin_core::block::OnEntityStepArgs {
        world: &world,
        position: &pos,
        block,
        state: world.get_block_state(&pos),
        entity: player.as_ref(),
        ignored: &std::cell::Cell::new(false),
    });
    let saved = world.get_block_entity_nbt(&pos).ok_or("missing sensor")?;
    let sensor = Arc::new(Sensor::<false>::from_nbt(&saved, pos));
    world.add_block_entity(sensor.clone());
    let reload_particle = {
        let data = sensor.vibration.lock().unwrap();
        assert_eq!(data.delay, 1);
        assert_eq!(data.current.as_ref().unwrap().event, GameEvent::BlockPlace);
        let (step, time) = data.candidate.as_ref().unwrap();
        assert_eq!(
            (*time, step.event, step.source),
            (
                world.get_world_age(),
                GameEvent::Step,
                Some(player.get_entity().entity_uuid)
            )
        );
        data.reload_particle
    };
    assert!(reload_particle);
    let adjacent = Vector2::new(-1, -1);
    let (_, chunk) = world
        .level
        .loaded_chunks
        .remove(&adjacent)
        .ok_or("missing neighbor")?;
    world
        .level
        .read_chunk_sync(&pos.chunk_position(), |chunk| {
            chunk.mark_dirty(true);
            world.before_chunk_save(chunk, false);
            chunk.mark_dirty(false);
        })
        .ok_or("missing sensor chunk")?;
    sensor.clear_dirty();
    sensor.tick(&world);
    assert!(!sensor.is_dirty());
    world
        .level
        .read_chunk_sync(&pos.chunk_position(), |chunk| {
            world.before_chunk_save(chunk, true);
        })
        .ok_or("missing sensor chunk")?;
    assert!(world.get_live_block_entity(&pos).is_none());
    let live = world
        .get_block_entity(&pos)
        .ok_or("missing pending delivery")?;
    let sensor = live
        .as_any()
        .downcast_ref::<Sensor<false>>()
        .ok_or("wrong listener")?;
    sensor.tick(&world);
    assert!(sensor.vibration.lock().unwrap().current.is_some());
    world.level.loaded_chunks.insert(adjacent, chunk);
    sensor.tick(&world);
    assert_eq!(sensor.last_vibration_frequency.load(Ordering::Relaxed), 13);
    world.tick(&server);
    let data = world
        .get_block_entity_nbt(&pos)
        .ok_or("missing active sensor")?;
    let listener = data.get_compound("listener").unwrap();
    assert!(listener.get_compound("event").is_none());
    assert!(
        listener
            .get_compound("selector")
            .unwrap()
            .get_compound("event")
            .is_none()
    );
    assert_eq!(data.get_int("last_vibration_frequency"), Some(13));
    world.level.shutdown().await;
    Ok(())
}

#[test]
fn sculk_sensor_restores_only_supported_vibrations() {
    let pos = BlockPos::new(1, 64, 1);
    let point = pos.to_centered_f64();
    let event =
        |kind| VibrationInfo::from_context(kind, point, point, &GameEventContext::new(None, None));
    for (current, candidate) in [
        (GameEvent::Shriek, GameEvent::Step),
        (GameEvent::Step, GameEvent::Shriek),
    ] {
        let data = VibrationData {
            current: Some(event(current)),
            candidate: Some((event(candidate), 12)),
            ..VibrationData::default()
        };
        let mut nbt = NbtCompound::new();
        nbt.put_compound("listener", data.write_nbt());
        let sensor = Sensor::<false>::from_nbt(&nbt, pos);
        let mut restored = sensor.vibration.into_inner().unwrap();
        assert_eq!(restored.current.is_some(), current == GameEvent::Step);
        assert_eq!(restored.candidate.is_some(), candidate == GameEvent::Step);
        assert!(restored.tick(13, point, || true, |_, _| false));
        assert_eq!(restored.current.unwrap().event, GameEvent::Step);
    }
}

struct SensorObserver {
    pos: BlockPos,
    clicks: AtomicI32,
    replace: AtomicBool,
    reload: AtomicBool,
}

impl EventRwHandler<BlockPhysicsEvent> for SensorObserver {
    fn handle<'a>(
        &'a self,
        _server: &'a Arc<Server>,
        event: &'a mut BlockPhysicsEvent,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if event.changed_pos != self.pos {
                return;
            }
            let state = event.world.get_block_state_id(&self.pos);
            if state.to_block().id != BlockId::SCULK_SENSOR {
                return;
            }
            let mut props = SculkSensorLikeProperties::from_state_id(state);
            if self.reload.load(Ordering::Relaxed) {
                if event.block_pos == self.pos.down() {
                    let nbt = event.world.get_block_entity_nbt(&self.pos).unwrap();
                    event
                        .world
                        .add_block_entity(Arc::new(Sensor::<false>::from_nbt(&nbt, self.pos)));
                }
                return;
            }
            let wet = props.sculk_sensor_phase == SculkSensorPhase::Active;
            if wet != props.waterlogged {
                props.waterlogged = wet;
                event.world.set_block_state(
                    &self.pos,
                    props.to_state_id(&Block::SCULK_SENSOR),
                    BlockFlags::NOTIFY_ALL,
                );
            }
        })
    }
}

impl EventRwHandler<GenericGameEvent> for SensorObserver {
    fn handle<'a>(
        &'a self,
        server: &'a Arc<Server>,
        event: &'a mut GenericGameEvent,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if event.event_key == GameEvent::SculkSensorTendrilsClicking.name() {
                self.clicks.fetch_add(1, Ordering::Relaxed);
            } else if event.event_key == GameEvent::Resonate1.name()
                && self.replace.swap(false, Ordering::Relaxed)
            {
                let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
                world.add_block_entity(Arc::new(Sensor::<false>::new(self.pos)));
            }
        })
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sculk_sensor_rechecks_phase_and_identity_during_callbacks()
-> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    load_chunks(&world);
    let pos = BlockPos::new(4, 64, 4);
    world.set_block_state(
        &pos,
        Block::SCULK_SENSOR.default_state.id,
        BlockFlags::NOTIFY_ALL,
    );
    world.set_block_state(
        &pos.down(),
        Block::AMETHYST_BLOCK.default_state.id,
        BlockFlags::NOTIFY_ALL,
    );
    let observer = Arc::new(SensorObserver {
        pos,
        clicks: AtomicI32::new(0),
        replace: AtomicBool::new(false),
        reload: AtomicBool::new(false),
    });
    server
        .plugin_manager
        .register_blocking::<BlockPhysicsEvent, _>(observer.clone(), EventPriority::Normal, None);
    server
        .plugin_manager
        .register_blocking::<GenericGameEvent, _>(observer.clone(), EventPriority::Normal, None);
    let state = || SculkSensorLikeProperties::from_state_id(world.get_block_state_id(&pos));
    assert_eq!(state().sculk_sensor_phase, SculkSensorPhase::Inactive);
    let step = || world.emit_game_event(GameEvent::Step.name(), Vector3::new(5.5, 64.5, 4.5));
    step();
    world.tick(&server);
    assert!(state().waterlogged);
    assert_eq!(observer.clicks.load(Ordering::Relaxed), 1);
    for _ in 0..30 {
        world.tick(&server);
    }
    assert_eq!(state().sculk_sensor_phase, SculkSensorPhase::Cooldown);
    assert!(!state().waterlogged);
    for _ in 0..10 {
        world.tick(&server);
    }
    assert_eq!(state().sculk_sensor_phase, SculkSensorPhase::Inactive);
    observer.replace.store(true, Ordering::Relaxed);
    step();
    world.tick(&server);
    assert!(!observer.replace.load(Ordering::Relaxed));
    assert_eq!(observer.clicks.load(Ordering::Relaxed), 1);
    for _ in 0..40 {
        world.tick(&server);
    }
    let lamp = BlockPos::new(5, 63, 4);
    world.set_block_state(
        &pos.down(),
        Block::STONE.default_state.id,
        BlockFlags::NOTIFY_ALL,
    );
    world.set_block_state(
        &lamp,
        Block::REDSTONE_LAMP.default_state.id,
        BlockFlags::NOTIFY_ALL,
    );
    let lit = || {
        puffkin_data::block_properties::RedstoneOreLikeProperties::from_state_id(
            world.get_block_state_id(&lamp),
        )
        .lit
    };
    let installed = || world.get_live_block_entity(&pos).unwrap();
    assert!(!lit());
    observer.reload.store(true, Ordering::Relaxed);
    let inactive = installed();
    step();
    world.tick(&server);
    let active = installed();
    assert!(!Arc::ptr_eq(&inactive, &active));
    assert_eq!(state().sculk_sensor_phase, SculkSensorPhase::Active);
    assert_eq!(observer.clicks.load(Ordering::Relaxed), 1);
    assert!(lit(), "support did not power the lamp");
    for _ in 0..30 {
        world.tick(&server);
    }
    assert!(!Arc::ptr_eq(&active, &installed()));
    assert_eq!(state().sculk_sensor_phase, SculkSensorPhase::Cooldown);
    for elapsed in 1..=10 {
        world.tick(&server);
        assert_eq!(lit(), elapsed < 4, "cooldown tick {elapsed}");
    }
    assert_eq!(state().sculk_sensor_phase, SculkSensorPhase::Inactive);
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sculk_sensor_restored_far_from_source_has_minimum_power()
-> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    load_chunks(&world);
    let pos = BlockPos::new(4, 64, 4);
    world.set_block_state(
        &pos,
        Block::SCULK_SENSOR.default_state.id,
        BlockFlags::NOTIFY_ALL,
    );
    let origin = Vector3::new(50_004.5, 64.5, 4.5);
    let data = VibrationData {
        current: Some(VibrationInfo::from_context(
            GameEvent::Step,
            origin,
            pos.to_centered_f64(),
            &GameEventContext::new(None, None),
        )),
        ..VibrationData::default()
    };
    let mut nbt = NbtCompound::new();
    nbt.put_compound("listener", data.write_nbt());
    let sensor = Arc::new(Sensor::<false>::from_nbt(&nbt, pos));
    world.add_block_entity(sensor.clone());
    sensor.tick(&world);
    assert_eq!(
        SculkSensorLikeProperties::from_state_id(world.get_block_state_id(&pos)).power,
        1
    );
    world.level.shutdown().await;
    Ok(())
}

#[derive(Default)]
struct PlacementProbe(AtomicI32, AtomicI32);

impl EventRwHandler<BlockPlaceEvent> for PlacementProbe {
    fn handle<'a>(
        &'a self,
        _server: &'a Arc<Server>,
        event: &'a mut BlockPlaceEvent,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let world = event.player.world();
            let target = event.block_position;
            match self.1.fetch_add(1, Ordering::Relaxed) {
                0 => {
                    world.level.loaded_chunks.remove(&target.chunk_position());
                }
                1 => {
                    world.set_block_state(
                        &target,
                        Block::STONE.default_state.id,
                        BlockFlags::NOTIFY_ALL,
                    );
                }
                2 => {
                    world.set_block_state(
                        &target,
                        Block::DIRT.default_state.id,
                        BlockFlags::NOTIFY_ALL,
                    );
                }
                _ => {}
            }
        })
    }
}

impl EventRwHandler<GenericGameEvent> for PlacementProbe {
    fn handle<'a>(
        &'a self,
        _server: &'a Arc<Server>,
        event: &'a mut GenericGameEvent,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if event.event_key == GameEvent::BlockPlace.name() {
                self.0.fetch_add(1, Ordering::Relaxed);
            }
        })
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sculk_sensor_only_hears_successful_placement() -> Result<(), Box<dyn std::error::Error>> {
    use puffkin_core::block::BlockPlaceContext;
    use puffkin_data::{item::Item, item_stack::ItemStack};
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    load_chunks(&world);
    let (player, _peer) = test_support::java_sound_recipient(&server, &world, "SensorBuilder")?;
    player
        .permission_lvl
        .store(puffkin_util::permission::PermissionLvl::Four);
    player.get_entity().set_pos(Vector3::new(18.5, 64.0, 4.5));
    let sensor = BlockPos::new(13, 64, 4);
    let support = BlockPos::new(16, 63, 4);
    world.set_block_state(
        &sensor,
        Block::SCULK_SENSOR.default_state.id,
        BlockFlags::NOTIFY_ALL,
    );
    let probe = Arc::new(PlacementProbe::default());
    server
        .plugin_manager
        .register_blocking::<BlockPlaceEvent, _>(probe.clone(), EventPriority::Normal, None);
    server
        .plugin_manager
        .register_blocking::<GenericGameEvent, _>(probe.clone(), EventPriority::Normal, None);
    let place_context = BlockPlaceContext {
        clicked_pos: support,
        clicked_face: BlockDirection::Up,
        cursor_pos: Vector3::new(0.5, 1.0, 0.5),
        inside_block: false,
    };
    let target = support.up();
    let mut observations = Vec::new();
    for _ in 0..4 {
        world
            .level
            .loaded_chunks
            .insert(support.chunk_position(), ChunkData::empty_sync(1, 0));
        world.set_block_state(
            &support,
            Block::STONE.default_state.id,
            BlockFlags::NOTIFY_ALL,
        );
        let result = server
            .block_registry
            .place_block(
                &player,
                &Block::STONE,
                &server,
                &place_context,
                &ItemStack::new(1, &Item::STONE),
            )
            .map_err(|_| "placement rejected before write")?;
        let saved = world
            .get_block_entity_nbt(&sensor)
            .ok_or("missing sensor")?;
        observations.push((
            result.is_some(),
            world.get_block(&target).id,
            probe.0.load(Ordering::Relaxed),
            selected_event(&saved)
                .and_then(|n| n.get_string("game_event"))
                .map(str::to_owned),
        ));
    }
    assert_eq!(
        observations,
        [
            (false, Block::AIR.id, 0, None),
            (false, Block::STONE.id, 0, None),
            (false, Block::DIRT.id, 0, None),
            (
                true,
                Block::STONE.id,
                1,
                Some("minecraft:block_place".to_owned())
            ),
        ]
    );
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sculk_sensor_only_hears_successful_ignition() -> Result<(), Box<dyn std::error::Error>> {
    use puffkin_core::block::registry::BlockActionResult;
    use puffkin_core::item::ItemBehaviour;
    use puffkin_data::{item::Item, item_stack::ItemStack};
    use puffkin_items::ignite::{fire_charge::FireChargeItem, flint_and_steel::FlintAndSteelItem};
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    load_chunks(&world);
    let (player, _peer) = test_support::java_sound_recipient(&server, &world, "SensorIgniter")?;
    let sensor = BlockPos::new(13, 64, 4);
    let support = BlockPos::new(15, 64, 4);
    let target = BlockPos::new(16, 64, 4);
    world.set_block_state(
        &support,
        Block::OAK_PLANKS.default_state.id,
        BlockFlags::NOTIFY_ALL,
    );
    let probe = Arc::new(PlacementProbe::default());
    server
        .plugin_manager
        .register_blocking::<GenericGameEvent, _>(probe.clone(), EventPriority::Normal, None);
    let mut observations = Vec::new();
    let mut signals = Vec::new();
    for (tool, item) in [
        (
            &FlintAndSteelItem as &dyn ItemBehaviour,
            &Item::FLINT_AND_STEEL,
        ),
        (&FireChargeItem, &Item::FIRE_CHARGE),
    ] {
        world.set_block_state(
            &sensor,
            Block::SCULK_SENSOR.default_state.id,
            BlockFlags::NOTIFY_ALL,
        );
        world.add_block_entity(Arc::new(Sensor::<false>::new(sensor)));
        probe.0.store(0, Ordering::Relaxed);
        world.level.loaded_chunks.remove(&target.chunk_position());
        for loaded in [false, true] {
            if loaded {
                world
                    .level
                    .loaded_chunks
                    .insert(target.chunk_position(), ChunkData::empty_sync(1, 0));
            }
            let mut stack = ItemStack::new(1, item);
            let result = tool.use_on_block(
                &mut stack,
                &player,
                support,
                BlockDirection::East,
                Vector3::new(1.0, 0.5, 0.5),
                &Block::OAK_PLANKS,
                &server,
            );
            let saved = world
                .get_block_entity_nbt(&sensor)
                .ok_or("missing sensor")?;
            let event = selected_event(&saved);
            if loaded {
                for _ in 0..3 {
                    world.tick(&server);
                }
                let active = world
                    .get_block_entity_nbt(&sensor)
                    .ok_or("missing active sensor")?;
                let power =
                    SculkSensorLikeProperties::from_state_id(world.get_block_state_id(&sensor))
                        .power;
                signals.push((
                    event.and_then(|n| n.get_float("distance")),
                    power,
                    active.get_int("last_vibration_frequency"),
                ));
            }
            observations.push((
                result == BlockActionResult::Success,
                world.get_block(&target).id == Block::FIRE.id,
                stack.is_empty() || stack.get_damage() > 0,
                probe.0.load(Ordering::Relaxed),
                event.and_then(|n| n.get_uuid("source")),
            ));
        }
    }
    let rejected = (false, false, false, 0, None);
    let accepted = (true, true, true, 1, Some(player.get_entity().entity_uuid));
    assert_eq!(observations, [rejected, accepted, rejected, accepted]);
    assert_eq!(
        signals,
        [(Some(2.0), 12, Some(13)), (Some(3.0), 10, Some(13))]
    );
    world.level.shutdown().await;
    Ok(())
}
