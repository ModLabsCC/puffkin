mod bulk_edit;
mod end;
mod entities;
mod explosion;
mod generated_area;
mod generation;
mod late_peaceful_tests;
mod loot;
mod map;
mod poi;
mod scoreboard;
mod spawner;
mod tnt_bench;

use crate::test_support::{set_test_ticket, wait_for_entities, wait_until};
use puffkin_core::block::common::daylight_detector;
use puffkin_core::plugin::server::packet::PacketSentEvent;
use puffkin_core::plugin::{BoxFuture, EventRwHandler};
use puffkin_core::server::Server;
use puffkin_data::Block;
use puffkin_data::packet::clientbound::play::SOUND;
use puffkin_data::sound::Sound;
use puffkin_nbt::compound::NbtCompound;
use puffkin_protocol::ser::NetworkReadExt;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector2::Vector2;
use puffkin_world::chunk::io::Dirtiable;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

#[derive(Default)]
struct TogglePitches(Mutex<Vec<u32>>);

impl EventRwHandler<PacketSentEvent> for TogglePitches {
    fn handle<'a>(
        &'a self,
        _server: &'a Arc<Server>,
        event: &'a mut PacketSentEvent,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async {
            let mut payload = event.payload.as_ref();
            if event.packet_id == SOUND.0
                && let Ok(id) = payload.get_var_int()
                && [
                    Sound::BlockWoodenDoorOpen,
                    Sound::BlockWoodenTrapdoorOpen,
                    Sound::BlockFenceGateOpen,
                ]
                .iter()
                .any(|sound| id.0 == i32::from(*sound as u16) + 1)
                && payload.get_var_int().is_ok()
                // Three i32 position fields and one f32 volume precede the pitch.
                && let Some(pitch) = payload.get(16..20)
                && let Ok(bytes) = <[u8; 4]>::try_from(pitch)
            {
                self.0
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(u32::from_be_bytes(bytes));
            }
        })
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn wind_burst_block_toggles_draw_from_the_world_random()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::test_support;
    use puffkin_core::world::{BlockFlags, BlockInteraction, Explosion};
    use puffkin_core::{entity::EntityBase, plugin::EventPriority};
    use puffkin_data::{block_properties::OakTrapdoorLikeProperties, dimension::Dimension};
    use puffkin_util::random::RandomSource;

    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let (player, mut peer) = test_support::java_sound_recipient(&server, &world, "WindSoundTest")?;
    player
        .get_entity()
        .set_pos(puffkin_util::math::vector3::Vector3::new(8.5, 64.0, 8.5));
    let pitches = Arc::new(TogglePitches::default());
    server
        .plugin_manager
        .register_blocking(pitches.clone(), EventPriority::Normal, None);
    let expected = RandomSource::from_seed(19);
    world.random().set_seed(19);
    let next_draw = || world.random().next_f32().to_bits();
    let position = BlockPos::new(0, 64, 0);
    world.level.loaded_chunks.insert(
        position.chunk_position(),
        puffkin_world::chunk::ChunkData::empty_sync(0, 0),
    );
    let trigger = Explosion::new(
        3.0,
        position.to_centered_f64(),
        BlockInteraction::TriggerBlock,
    );
    let keep = Explosion::new(3.0, position.to_centered_f64(), BlockInteraction::Keep);

    for block in [
        &Block::OAK_DOOR,
        &Block::OAK_TRAPDOOR,
        &Block::OAK_FENCE_GATE,
    ] {
        let initial = block.default_state.id;
        world.set_block_state(&position, initial, BlockFlags::empty());
        world
            .block_registry
            .explode(block, &world, &position, &keep);
        assert_eq!(world.get_block_state_id(&position), initial);
        assert_eq!(next_draw(), expected.next_f32().to_bits());

        world
            .block_registry
            .explode(block, &world, &position, &trigger);
        assert_ne!(world.get_block_state_id(&position), initial);
        test_support::wait_for_java_packets(&player, &mut peer).await?;
        let pitch = expected.next_f32() * 0.1 + 0.9;
        assert_eq!(
            std::mem::take(
                &mut *pitches
                    .0
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner),
            ),
            [pitch.to_bits()],
        );
        assert_eq!(next_draw(), expected.next_f32().to_bits());
    }

    let mut powered = OakTrapdoorLikeProperties::default(&Block::OAK_TRAPDOOR);
    powered.powered = true;
    for (block, state_id) in [
        (&Block::IRON_TRAPDOOR, Block::IRON_TRAPDOOR.default_state.id),
        (
            &Block::OAK_TRAPDOOR,
            powered.to_state_id(&Block::OAK_TRAPDOOR),
        ),
    ] {
        world.set_block_state(&position, state_id, BlockFlags::empty());
        world
            .block_registry
            .explode(block, &world, &position, &trigger);
        assert_eq!(world.get_block_state_id(&position), state_id);
    }
    server.stop();
    server.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn generated_wet_vein_retries_an_owner_reserved_as_a_neighbor()
-> Result<(), Box<dyn std::error::Error>> {
    use puffkin_data::block_properties::WaterLikeProperties;
    use puffkin_nbt::tag::NbtTag;
    use puffkin_world::{chunk::ChunkData, generation::feature::features::sculk::vein::VeinRules};
    use rustc_hash::FxHashSet;

    let folder = tempfile::tempdir()?;
    let world = crate::test_support::world(&folder);
    let source = Block::WATER.default_state.id;
    let first = BlockPos::new(8, 64, 0);
    let second = BlockPos::new(8, 64, -16);
    let owner = ChunkData::empty_sync(0, 0);
    let north = ChunkData::empty_sync(0, -1);
    let outlet = ChunkData::empty_sync(0, -2);
    for (chunk, pos) in [(&owner, first), (&north, second)] {
        world
            .level
            .loaded_chunks
            .insert(pos.chunk_position(), chunk.clone());
        chunk.set_block_absolute_y(8, 64, 0, source);
        chunk.custom_data.lock().unwrap().put(
            VeinRules::PENDING_VEINS,
            NbtTag::LongArray(vec![pos.as_long()]),
        );
    }
    let loaded = Vector2::new(0, -2);
    world.finish_chunk_veins(&owner, |_| {
        // The last neighbor arrives while the first flow has north reserved.
        world.level.loaded_chunks.insert(loaded, outlet.clone());
        world.finish_sculk_veins(&FxHashSet::from_iter([loaded]));
        assert_eq!(
            world.get_block_state_id(&second.down()),
            Block::AIR.default_state.id
        );
    });
    world.finish_sculk_veins(&FxHashSet::default());
    let falling = WaterLikeProperties { level: 8 }.to_state_id(&Block::WATER);
    assert_eq!(world.get_block_state_id(&second.down()), falling);
    assert!(
        north
            .custom_data
            .lock()
            .unwrap()
            .get_long_array(VeinRules::PENDING_VEINS)
            .is_none()
    );
    assert!(world.wet_vein_retries.is_empty());
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn generated_wet_vein_rechecks_discharged_water_after_reload()
-> Result<(), Box<dyn std::error::Error>> {
    use puffkin_data::block_properties::{
        BubbleColumnLikeProperties, SculkSensorLikeProperties, SculkShriekerLikeProperties,
        WaterLikeProperties,
    };
    use puffkin_nbt::tag::NbtTag;
    use puffkin_world::{chunk::ChunkData, generation::feature::features::sculk::vein::VeinRules};
    use rustc_hash::FxHashSet;

    let folder = tempfile::tempdir()?;
    let world = crate::test_support::world(&folder);
    let chunk = ChunkData::empty_sync(0, 0);
    let owner = Vector2::new(0, 0);
    let mut sensor = SculkSensorLikeProperties::default(&Block::SCULK_SENSOR);
    sensor.waterlogged = true;
    let sensor = sensor.to_state_id(&Block::SCULK_SENSOR);
    let mut shrieker = SculkShriekerLikeProperties::default(&Block::SCULK_SHRIEKER);
    shrieker.waterlogged = true;
    shrieker.can_summon = true;
    let shrieker = shrieker.to_state_id(&Block::SCULK_SHRIEKER);
    let source = Block::WATER.default_state.id;
    let east = WaterLikeProperties { level: 1 }.to_state_id(&Block::WATER);
    let bubble = BubbleColumnLikeProperties { drag: true }.to_state_id(&Block::BUBBLE_COLUMN);
    let magma = Block::MAGMA_BLOCK.default_state.id;
    let stone = Block::STONE.default_state.id;
    let sculk = Block::SCULK.default_state.id;
    // One save before the first fluid tick. Enclosed growths cannot get a
    // neighbor update from an outlet, so only shape processing schedules water.
    let cases = [
        (64, sensor, sculk, sensor, east),
        (68, shrieker, sculk, shrieker, east),
        (72, source, magma, bubble, east),
        (76, source, stone, source, east),
        (80, sensor, sculk, sensor, stone),
        (84, shrieker, sculk, shrieker, stone),
    ];
    let mut marks = Vec::new();
    for (y, initial, floor, _, outlet) in cases {
        chunk.set_block_absolute_y(8, y, 8, initial);
        chunk.set_block_absolute_y(8, y - 1, 8, floor);
        for (x, z) in [(7, 8), (8, 7), (8, 9)] {
            chunk.set_block_absolute_y(x, y, z, sculk);
        }
        if outlet == stone {
            chunk.set_block_absolute_y(9, y, 8, stone);
            chunk.set_block_absolute_y(8, y + 1, 8, stone);
        }
        marks.push(BlockPos::new(8, y, 8).as_long());
    }
    chunk
        .custom_data
        .lock()
        .unwrap()
        .put(VeinRules::PENDING_VEINS, NbtTag::LongArray(marks));
    let saved = chunk.internal_to_pump_bytes()?;
    let resumed = Arc::new(ChunkData::internal_from_bytes(&saved, owner)?);
    world.level.loaded_chunks.insert(owner, resumed.clone());
    world.finish_sculk_veins(&FxHashSet::from_iter([owner]));
    for (y, _, _, expected, outlet) in cases {
        let pos = BlockPos::new(8, y, 8);
        assert_eq!(world.get_block_state_id(&pos), expected);
        assert_eq!(world.get_block_state_id(&pos.east()), outlet);
        if outlet == stone {
            assert!(world.is_fluid_tick_scheduled(&pos, &puffkin_data::fluid::Fluid::WATER));
        }
    }
    world.finish_chunk_veins(&resumed, |_| panic!("already processed after loading"));
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn generated_wet_vein_resumes_after_neighbor_unload_without_ticking_twice()
-> Result<(), Box<dyn std::error::Error>> {
    use puffkin_data::block_properties::GlowLichenLikeProperties;
    use puffkin_nbt::tag::NbtTag;
    use puffkin_world::{chunk::ChunkData, generation::feature::features::sculk::vein::VeinRules};
    let folder = tempfile::tempdir()?;
    let world = crate::test_support::world(&folder);
    let pos = BlockPos::new(8, 64, 0);
    let owner = pos.chunk_position();
    let neighbor = pos.north().chunk_position();
    let north = ChunkData::empty_sync(0, -1);
    north.set_block_absolute_y(8, 64, 15, Block::STONE.default_state.id);
    for (encode, retain, discharged) in [
        ChunkData::internal_to_bytes,
        ChunkData::internal_to_pump_bytes as fn(&ChunkData) -> _,
    ]
    .into_iter()
    .flat_map(|encode| {
        [
            (encode, true, false),
            (encode, false, false),
            (encode, false, true),
        ]
    }) {
        world.level.loaded_chunks.insert(neighbor, north.clone());
        let chunk = ChunkData::empty_sync(0, 0);
        let mut wet = GlowLichenLikeProperties::default(&Block::SCULK_VEIN);
        wet.north = retain;
        wet.down = true;
        wet.waterlogged = true;
        let initial = if discharged {
            Block::WATER.default_state.id
        } else {
            wet.to_state_id(&Block::SCULK_VEIN)
        };
        chunk.set_block_absolute_y(8, 64, 0, initial);
        chunk.custom_data.lock().unwrap().put(
            VeinRules::PENDING_VEINS,
            NbtTag::LongArray(vec![pos.as_long()]),
        );
        world.level.loaded_chunks.insert(owner, chunk.clone());
        world.finish_chunk_veins(&chunk, |target| {
            let water = &puffkin_data::fluid::Fluid::WATER;
            world
                .block_registry
                .get_puffkin_fluid(water.id)
                .unwrap()
                .on_scheduled_tick(&world, water, &target);
            world.level.loaded_chunks.remove(&neighbor);
        });
        wet.down = false;
        let supported = if retain {
            wet.to_state_id(&Block::SCULK_VEIN)
        } else {
            Block::WATER.default_state.id
        };
        assert_eq!(world.get_block_state_id(&pos), supported);
        assert_eq!(world.get_block(&pos.down()), &Block::WATER);
        let saved = encode(&chunk)?;
        world.level.loaded_chunks.remove(&owner);
        world.level.loaded_chunks.insert(neighbor, north.clone());
        let resumed = Arc::new(ChunkData::internal_from_bytes(&saved, owner)?);
        world.level.loaded_chunks.insert(owner, resumed.clone());
        world.finish_chunk_veins(&resumed, |_| {
            panic!("flow already completed before unloading")
        });
        assert_eq!(
            world.get_block_state_id(&pos),
            if retain || discharged {
                supported
            } else {
                Block::AIR.default_state.id
            }
        );
        assert!(
            resumed
                .custom_data
                .lock()
                .unwrap()
                .get_long_array(VeinRules::PENDING_VEINS)
                .is_none()
        );
        if !retain {
            continue;
        }
        resumed.custom_data.lock().unwrap().put(
            VeinRules::PENDING_VEINS,
            NbtTag::LongArray(vec![pos.as_long()]),
        );
        world.finish_chunk_veins(&resumed, |_| {
            resumed.set_block_absolute_y(8, 64, 0, Block::STONE.default_state.id);
        });
        assert_eq!(world.get_block(&pos), &Block::STONE);
    }
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn generated_wet_vein_handles_partial_face_removal_and_discharge()
-> Result<(), Box<dyn std::error::Error>> {
    use puffkin_data::block_properties::{GlowLichenLikeProperties, WaterLikeProperties};
    use puffkin_nbt::tag::NbtTag;
    use puffkin_world::{chunk::ChunkData, generation::feature::features::sculk::vein::VeinRules};
    use rustc_hash::FxHashSet;

    let folder = tempfile::tempdir()?;
    let world = crate::test_support::world(&folder);
    let chunk = ChunkData::empty_sync(0, 0);
    let pos = BlockPos::new(8, 64, 8);
    let owner = pos.chunk_position();
    world.level.loaded_chunks.insert(owner, chunk.clone());
    let mut wet = GlowLichenLikeProperties::default(&Block::SCULK_VEIN);
    wet.waterlogged = true;
    wet.north = true;
    wet.down = true;
    let air = Block::AIR.default_state.id;
    let source = Block::WATER.default_state.id;
    let falling = WaterLikeProperties { level: 8 }.to_state_id(&Block::WATER);
    for (initial, expected) in [(wet.to_state_id(&Block::SCULK_VEIN), air), (source, source)] {
        chunk.set_block_absolute_y(8, 64, 8, initial);
        chunk.set_block_absolute_y(8, 63, 8, air);
        chunk.custom_data.lock().unwrap().put(
            VeinRules::PENDING_VEINS,
            NbtTag::LongArray(vec![pos.as_long()]),
        );
        world.finish_sculk_veins(&FxHashSet::from_iter([owner]));
        assert_eq!(world.get_block_state_id(&pos.down()), falling);
        assert_eq!(world.get_block_state_id(&pos), expected);
    }
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn generated_wet_vein_defers_only_its_owner_unload() -> Result<(), Box<dyn std::error::Error>>
{
    use puffkin_data::block_properties::{GlowLichenLikeProperties, WaterLikeProperties};
    use puffkin_nbt::tag::NbtTag;
    use puffkin_world::generation::feature::features::sculk::vein::VeinRules;
    use std::{sync::atomic::Ordering, time::Duration};

    let folder = tempfile::tempdir()?;
    let pos = BlockPos::new(3960, 160, 2472);
    let owner = pos.chunk_position();
    let other = Vector2::new(owner.x + 1, owner.y);
    let server = crate::test_support::server(&folder).await?;
    let world = server
        .worlds
        .load()
        .first()
        .cloned()
        .ok_or("missing overworld")?;
    set_test_ticket(&world, owner, true);
    set_test_ticket(&world, other, true);
    let chunk = world.level.get_or_fetch_chunk(owner, Arc::clone).await;
    world.level.get_or_fetch_chunk(other, |_| ()).await;
    let mut wet = GlowLichenLikeProperties::default(&Block::SCULK_VEIN);
    wet.down = true;
    wet.waterlogged = true;
    chunk.set_block_absolute_y(8, 160, 8, wet.to_state_id(&Block::SCULK_VEIN));
    chunk.set_block_absolute_y(8, 159, 8, Block::AIR.default_state.id);
    chunk.custom_data.lock().unwrap().put(
        VeinRules::PENDING_VEINS,
        NbtTag::LongArray(vec![pos.as_long()]),
    );
    chunk.mark_dirty(true);

    // Pause after the fluid changes the world, before the final shape write.
    let (flowed, mut barrier) = tokio::sync::mpsc::unbounded_channel();
    let (resume, paused) = std::sync::mpsc::channel();
    let worker = world.clone();
    let flow = tokio::task::spawn_blocking(move || {
        worker.finish_chunk_veins(&chunk, |target| {
            let water = &puffkin_data::fluid::Fluid::WATER;
            worker
                .block_registry
                .get_puffkin_fluid(water.id)
                .unwrap()
                .on_scheduled_tick(&worker, water, &target);
            flowed.send(()).unwrap();
            paused.recv_timeout(Duration::from_secs(10)).unwrap();
        });
    });
    tokio::time::timeout(crate::test_support::HANG_TIMEOUT, barrier.recv())
        .await?
        .ok_or("missing water update")?;
    set_test_ticket(&world, owner, false);
    set_test_ticket(&world, other, false);
    world.level.should_unload.store(true, Ordering::Relaxed);
    world.level.level_channel.notify();
    wait_until(Duration::from_secs(5), || {
        !world.level.is_chunk_loaded(&other)
    })
    .await?;
    assert!(world.level.is_chunk_loaded(&owner));
    resume.send(())?;
    flow.await?;
    wait_until(Duration::from_secs(5), || {
        !world.level.is_chunk_loaded(&owner)
    })
    .await?;
    server.shutdown().await;

    let reopened = crate::test_support::server(&folder).await?;
    let next = reopened
        .worlds
        .load()
        .first()
        .cloned()
        .ok_or("missing reopened overworld")?;
    set_test_ticket(&next, owner, true);
    let resumed = next.level.get_or_fetch_chunk(owner, Arc::clone).await;
    assert!(
        resumed
            .custom_data
            .lock()
            .unwrap()
            .get_long_array(VeinRules::PENDING_VEINS)
            .is_none()
    );
    assert_eq!(next.get_block_state_id(&pos), Block::AIR.default_state.id);
    assert_eq!(
        next.get_block_state_id(&pos.down()),
        WaterLikeProperties { level: 8 }.to_state_id(&Block::WATER)
    );
    reopened.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn generated_wet_vein_ticks_before_shape_update_after_neighbor_load()
-> Result<(), Box<dyn std::error::Error>> {
    use puffkin_data::block_properties::{GlowLichenLikeProperties, WaterLikeProperties};
    use puffkin_nbt::tag::NbtTag;
    use puffkin_world::{chunk::ChunkData, generation::feature::features::sculk::vein::VeinRules};
    use rustc_hash::FxHashSet;

    let folder = tempfile::tempdir()?;
    let world = crate::test_support::world(&folder);
    let pos = BlockPos::new(8, 64, 0);
    let owner = pos.chunk_position();
    let neighbor = pos.north().chunk_position();
    for hole in [true, false] {
        for retain in [true, false] {
            let chunk = ChunkData::empty_sync(0, 0);
            let mut vein = GlowLichenLikeProperties::default(&Block::SCULK_VEIN);
            vein.waterlogged = true;
            vein.down = hole || retain;
            vein.north = !hole || retain;
            let initial = vein.to_state_id(&Block::SCULK_VEIN);
            chunk.set_block_absolute_y(8, 64, 0, initial);
            let stone = Block::STONE.default_state.id;
            let air = Block::AIR.default_state.id;
            chunk.set_block_absolute_y(7, 64, 0, stone);
            chunk.set_block_absolute_y(8, 64, 1, stone);
            if !hole {
                chunk.set_block_absolute_y(8, 63, 0, stone);
                chunk.set_block_absolute_y(9, 63, 0, stone);
            }
            chunk.custom_data.lock().unwrap().put(
                VeinRules::PENDING_VEINS,
                NbtTag::LongArray(vec![pos.as_long()]),
            );
            world.level.loaded_chunks.insert(owner, chunk.clone());
            world.finish_sculk_veins(&FxHashSet::from_iter([owner]));
            assert_eq!(world.get_block_state_id(&pos), initial);
            assert_eq!(world.get_block_state_id(&pos.east()), air);

            let saved = chunk.internal_to_bytes()?;
            let resumed = Arc::new(ChunkData::internal_from_bytes(&saved, owner)?);
            world.level.loaded_chunks.insert(owner, resumed.clone());
            let north = ChunkData::empty_sync(0, -1);
            if hole {
                north.set_block_absolute_y(8, 64, 15, stone);
            } else {
                north.set_block_absolute_y(8, 63, 15, stone);
            }
            world.level.loaded_chunks.insert(neighbor, north);
            let outlet = if hole { pos.down() } else { pos.east() };
            world.set_block_light_level(&outlet, 12);
            assert_eq!(world.get_block_light_level(&outlet), Some(12));
            world.forced_chunks.lock().unwrap().insert(neighbor);
            world.update_active_chunks();

            let water = WaterLikeProperties {
                level: if hole { 8 } else { 1 },
            }
            .to_state_id(&Block::WATER);
            vein.down = !hole;
            vein.north = hole;
            assert_eq!(
                world.get_block_state_id(&pos),
                if retain {
                    vein.to_state_id(&Block::SCULK_VEIN)
                } else {
                    air
                }
            );
            assert_eq!(
                world.get_block_state_id(&pos.down()),
                if hole { water } else { stone }
            );
            assert_eq!(
                world.get_block_state_id(&pos.north()),
                if hole { stone } else { water }
            );
            assert_eq!(
                world.get_block_state_id(&pos.east()),
                if hole { air } else { water }
            );
            world.level.light_engine.drain_queued(&world.level);
            assert_eq!(world.get_block_light_level(&outlet), Some(0));
            assert!(
                resumed
                    .custom_data
                    .lock()
                    .unwrap()
                    .get_long_array(VeinRules::PENDING_VEINS)
                    .is_none()
            );
            resumed.set_block_absolute_y(8, 64, 0, initial);
            world.finish_sculk_veins(&FxHashSet::from_iter([owner]));
            assert_eq!(world.get_block_state_id(&pos), initial);
            world.forced_chunks.lock().unwrap().remove(&neighbor);
            world.update_active_chunks();
            world.level.loaded_chunks.remove(&neighbor);
            world.level.loaded_chunks.remove(&owner);
        }
    }
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn summon_updates_support_only_after_the_last_write_succeeds()
-> Result<(), Box<dyn std::error::Error>> {
    use puffkin_world::{chunk::ChunkData, world::BlockFlags};

    let folder = tempfile::tempdir()?;
    let world = crate::test_support::world(&folder);
    let arm = BlockPos::new(7, 65, 8);
    let other = BlockPos::new(9, 65, 8);
    world
        .level
        .loaded_chunks
        .insert(arm.chunk_position(), ChunkData::empty_sync(0, 0));
    let iron = Block::IRON_BLOCK.default_state.id;
    let torch = Block::TORCH.default_state.id;
    world.set_block_state(&arm, iron, BlockFlags::NOTIFY_ALL);
    world.set_block_state(&arm.up(), torch, BlockFlags::NOTIFY_ALL);
    let cells = [(arm, iron), (other, iron)];
    assert!(!world.clear_summon_blocks(&cells));
    assert_eq!(world.get_block_state_id(&arm), iron);
    assert_eq!(world.get_block_state_id(&arm.up()), torch);

    world.set_block_state(&other, iron, BlockFlags::NOTIFY_ALL);
    assert!(world.clear_summon_blocks(&cells));
    assert!(world.get_block_state(&arm.up()).is_air());
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn heart_removal_updates_support_after_a_silent_replacement()
-> Result<(), Box<dyn std::error::Error>> {
    use puffkin_world::{chunk::ChunkData, world::BlockFlags};

    let folder = tempfile::tempdir()?;
    let world = crate::test_support::world(&folder);
    let pos = BlockPos::new(8, 64, 8);
    let above = BlockPos::new(8, 65, 8);
    world
        .level
        .loaded_chunks
        .insert(pos.chunk_position(), ChunkData::empty_sync(0, 0));
    world.set_block_state(
        &pos,
        Block::CREAKING_HEART.default_state.id,
        BlockFlags::NOTIFY_ALL,
    );
    world.set_block_state(
        &above,
        Block::TORCH.default_state.id,
        BlockFlags::NOTIFY_ALL,
    );
    let air = Block::AIR.default_state.id;
    let change = world
        .write_block_state_if(&pos, air, |_| true)
        .ok_or("missing chunk")?;
    world.set_block_state(
        &pos,
        Block::CAVE_AIR.default_state.id,
        BlockFlags::UPDATE_KNOWN_SHAPE,
    );
    assert_eq!(world.get_block(&above), &Block::TORCH);
    world.on_block_state_set(&pos, change, air, BlockFlags::NOTIFY_ALL);
    assert_eq!(world.get_block(&pos), &Block::CAVE_AIR);
    assert!(world.get_block_state(&above).is_air());
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn pistons_finish_in_the_block_ticking_ring() -> Result<(), Box<dyn std::error::Error>> {
    use puffkin_data::{FacingExt, block_properties::StickyPistonLikeProperties};
    use puffkin_world::{chunk::ChunkData, world::BlockFlags};

    // Vanilla `shouldTickBlocksAt` reaches one chunk past entity ticking, for block events
    // and block entities.
    let folder = tempfile::tempdir()?;
    let world = crate::test_support::world(&folder);
    let active: Arc<rustc_hash::FxHashSet<_>> =
        Arc::new(std::iter::once(Vector2::new(0, 0)).collect());
    *world.active_chunks.write().map_err(|_| "active chunks")? = active.clone();
    let state = Block::PISTON.default_state.id;
    let facing = StickyPistonLikeProperties::from_state_id(state)
        .facing
        .to_block_direction();
    let (ring, beyond) = (BlockPos::new(24, 64, 8), BlockPos::new(40, 64, 8));
    for pos in [ring, beyond] {
        let chunk = pos.chunk_position();
        world
            .level
            .insert_loaded_chunk(chunk, ChunkData::empty_sync(chunk.x, chunk.y));
        world.set_block_state(&pos, state, BlockFlags::empty());
        let power = pos.offset(facing.opposite().to_offset());
        world.set_block_state(
            &power,
            Block::REDSTONE_BLOCK.default_state.id,
            BlockFlags::empty(),
        );
        world.add_synced_block_event(pos, &Block::PISTON, 0, facing.to_index());
    }
    world.flush_synced_block_events();
    let waiting: Vec<_> = world
        .synced_block_event_queue
        .lock()
        .map_err(|_| "block events")?
        .iter()
        .map(|event| event.pos)
        .collect();
    assert_eq!(waiting, [beyond]);

    let head = ring.offset(facing.to_offset());
    assert_eq!(world.get_block(&head), &Block::MOVING_PISTON);
    assert!(world.block_entities_to_tick(&active).is_empty());
    wait_for_entities(&world, head.chunk_position()).await?;
    assert!(world.block_entities_to_tick(&active).is_empty());
    world
        .level
        .get_tick_data(&mut puffkin_world::level::TickData::default(), &active);
    for _ in 0..3 {
        let ticking = world.block_entities_to_tick(&active);
        world.moving_blocks.tick(&world, ticking.iter().collect());
    }
    assert_eq!(world.get_block(&head), &Block::PISTON_HEAD);
    world.level.shutdown().await;
    Ok(())
}

/// Vanilla `PistonMovingBlockEntity.tick`: a moved block lands dry, and one that can't stay at
/// its new position breaks.
#[tokio::test]
async fn moving_block_lands_dry_or_breaks_without_support() -> Result<(), Box<dyn std::error::Error>>
{
    use puffkin_core::{block::entities::BlockEntity, world::PistonBlockEntity};
    use puffkin_data::{BlockDirection, BlockStateId};
    use puffkin_world::chunk::ChunkData;

    let folder = tempfile::tempdir()?;
    let world = crate::test_support::world(&folder);
    let pos = BlockPos::new(8, 64, 8);
    let chunk_pos = pos.chunk_position();
    let chunk = ChunkData::empty_sync(chunk_pos.x, chunk_pos.y);
    world.level.insert_loaded_chunk(chunk_pos, chunk);

    let dry = Block::OAK_FENCE.default_state.id;
    let wet = Block::OAK_FENCE
        .set_waterlogged(dry, true)
        .ok_or("a fence can be waterlogged")?;
    let torch = Block::TORCH.default_state.id;
    for (pushed, landed) in [(wet, dry), (torch, BlockStateId::AIR)] {
        world
            .level
            .set_block_state(&pos, Block::MOVING_PISTON.default_state.id);
        let pushed = pushed.to_state();
        let moving = PistonBlockEntity::new(pos, pushed, BlockDirection::Up, true, false);
        moving.current_progress.store(1.0);
        moving.tick(&world);
        assert_eq!(world.get_block_state_id(&pos), landed);
    }
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn scheduled_ticks_load_entities_outside_player_view()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::test_support::world;
    use puffkin_world::{chunk::ChunkData, tick::TickPriority, world::BlockFlags};

    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let pos = BlockPos::new(97, 64, 1);
    let chunk = pos.chunk_position();
    world
        .level
        .insert_loaded_chunk(chunk, ChunkData::empty_sync(chunk.x, chunk.y));
    *world.active_chunks.write().map_err(|_| "active chunks")? =
        Arc::new(std::iter::once(chunk).collect());
    world.set_block_state(&pos, Block::OBSERVER.default_state.id, BlockFlags::empty());
    world.schedule_block_tick(&Block::OBSERVER, pos, 1, TickPriority::Normal);
    world.tick_chunks();
    assert!(world.is_block_tick_scheduled(&pos, &Block::OBSERVER));

    wait_for_entities(&world, chunk).await?;
    world.tick_chunks();
    let state = world.get_block_state_id(&pos);
    assert!(puffkin_data::block_properties::ObserverLikeProperties::from_state_id(state).powered);
    *world.active_chunks.write().map_err(|_| "active chunks")? =
        Arc::new(std::iter::once(chunk.add_raw(1, 0)).collect());
    assert!(!world.entity_chunks_to_clean().contains(&chunk));
    *world.active_chunks.write().map_err(|_| "active chunks")? = Arc::default();
    assert!(world.entity_chunks_to_clean().contains(&chunk));
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn chunks_stay_loaded_while_scheduled_ticks_run() -> Result<(), Box<dyn std::error::Error>> {
    use puffkin_core::plugin::api::events::{
        EventPriority, block::block_physics::BlockPhysicsEvent,
    };
    use puffkin_world::{chunk::ChunkData, tick::TickPriority, world::BlockFlags};

    /// Records from inside the observer tick whether the scheduler may unload chunks.
    struct Probe(Arc<Mutex<Vec<bool>>>);

    impl EventRwHandler<BlockPhysicsEvent> for Probe {
        fn handle<'a>(
            &'a self,
            _server: &'a Arc<Server>,
            event: &'a mut BlockPhysicsEvent,
        ) -> BoxFuture<'a, ()> {
            self.0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(event.world.level.unloads_held());
            Box::pin(std::future::ready(()))
        }
    }

    let folder = tempfile::tempdir()?;
    let server = crate::test_support::server(&folder).await?;
    let world = server
        .worlds
        .load()
        .first()
        .cloned()
        .ok_or("missing overworld")?;
    let pos = BlockPos::new(1, 64, 1);
    let chunk = pos.chunk_position();
    world
        .level
        .insert_loaded_chunk(chunk, ChunkData::empty_sync(chunk.x, chunk.y));
    *world.active_chunks.write().map_err(|_| "active chunks")? =
        Arc::new(std::iter::once(chunk).collect());
    world
        .level
        .load_entity_chunk(chunk)
        .await
        .ok_or("entity chunk")?;
    world.set_block_state(&pos, Block::OBSERVER.default_state.id, BlockFlags::empty());
    let held = Arc::new(Mutex::new(Vec::new()));
    server.plugin_manager.register_blocking(
        Arc::new(Probe(held.clone())),
        EventPriority::Normal,
        None,
    );

    world.schedule_block_tick(&Block::OBSERVER, pos, 1, TickPriority::Normal);
    let recorded = || {
        held.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    };
    // Block ticks wait until the entity chunk is ready.
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while recorded().is_empty() {
            world.tick_chunks();
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    })
    .await?;
    let held = recorded();
    assert!(
        held.iter().all(|&held| held),
        "unloads were allowed mid-dispatch"
    );
    assert!(!world.level.unloads_held());
    server.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn observer_pulse_survives_a_save_and_reload_mid_tick()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::test_support::{load_entities, world as test_world};
    use puffkin_core::world::World;
    use puffkin_data::block_properties::{Facing, ObserverLikeProperties};
    use puffkin_world::{
        chunk::{ChunkData, format::anvil::SingleChunkDataSerializer},
        world::BlockFlags,
    };

    let pos = Vector2::new(0, 0);
    let target = BlockPos::new(1, 64, 1);
    let observer = BlockPos::new(1, 64, 2);
    let force = |world: &Arc<World>| {
        world
            .forced_chunks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(pos);
        world.update_active_chunks();
        load_entities(world, pos);
    };

    let saved = {
        let folder = tempfile::tempdir()?;
        let world = test_world(&folder);
        let chunk = ChunkData::empty_sync(0, 0);
        world.level.loaded_chunks.insert(pos, chunk.clone());
        force(&world);
        let mut props = ObserverLikeProperties::default(&Block::OBSERVER);
        props.facing = Facing::North;
        world.set_block_state(&target, Block::STONE.default_state.id, BlockFlags::empty());
        world.set_block_state(
            &observer,
            props.to_state_id(&Block::OBSERVER),
            BlockFlags::empty(),
        );
        world.set_block_state(
            &target,
            Block::DIRT.default_state.id,
            BlockFlags::NOTIFY_ALL,
        );
        assert!(world.is_block_tick_scheduled(&observer, &Block::OBSERVER));
        // One of the two ticks passes, then the chunk is saved and the level closes.
        world.tick_chunks();
        assert!(world.is_block_tick_scheduled(&observer, &Block::OBSERVER));
        let saved = chunk.to_pump_bytes()?;
        world.level.shutdown().await;
        saved
    };

    let folder = tempfile::tempdir()?;
    let world = test_world(&folder);
    let loaded = ChunkData::from_bytes(&saved, pos)?;
    world.level.insert_loaded_chunk(pos, Arc::new(loaded));
    // Takes the load notice, which registers the saved tick.
    force(&world);
    let trace: Vec<bool> = (0..6)
        .map(|_| {
            world.tick_chunks();
            ObserverLikeProperties::from_state_id(world.get_block_state_id(&observer)).powered
        })
        .collect();
    // The remaining tick runs first, then the 2 tick pulse ends.
    assert_eq!(trace, [true, true, false, false, false, false]);
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn reloaded_heart_retry_runs_without_another_neighbor_update()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::test_support::load_entities;
    use puffkin_data::block_properties::{
        Axis, CreakingHeartLikeProperties, CreakingHeartState, PaleOakWoodLikeProperties,
    };
    use puffkin_world::{
        chunk::{ChunkData, format::anvil::SingleChunkDataSerializer},
        tick::TickPriority,
    };

    let pos = BlockPos::new(15, 64, 8);
    let chunk_pos = pos.chunk_position();
    let log = PaleOakWoodLikeProperties { axis: Axis::X }.to_state_id(&Block::PALE_OAK_LOG);
    let (drained, saved) = {
        let folder = tempfile::tempdir()?;
        let world = crate::test_support::world(&folder);
        let chunk = ChunkData::empty_sync(0, 0);
        let heart = CreakingHeartLikeProperties {
            axis: Axis::X,
            natural: true,
            creaking_heart_state: CreakingHeartState::Uprooted,
        };
        chunk.set_block_absolute_y(14, 64, 8, log);
        chunk.set_block_absolute_y(15, 64, 8, heart.to_state_id(&Block::CREAKING_HEART));
        world.level.loaded_chunks.insert(chunk_pos, chunk.clone());
        load_entities(&world, chunk_pos);
        chunk.mark_dirty(false);
        world.level.schedule_persistent_block_tick(
            &Block::CREAKING_HEART,
            pos,
            1,
            TickPriority::Normal,
        );
        assert!(chunk.is_dirty());
        world.tick_chunks();
        let mut due = puffkin_world::level::TickData::default();
        world
            .level
            .get_tick_data(&mut due, &std::iter::once(chunk_pos).collect());
        let [check] = due.block_ticks.as_slice() else {
            return Err("expected exactly one heart check".into());
        };
        assert_eq!(check.position, pos);
        assert_eq!(check.value, &Block::CREAKING_HEART);

        // The save worker clears dirty before serializing. Pause dispatch until
        // this snapshot has missed the drained check.
        chunk.mark_dirty(false);
        let snapshot = ChunkData::from_bytes(&chunk.to_pump_bytes()?, chunk_pos)?;
        assert!(!snapshot.block_ticks.is_scheduled(pos, check.value));
        assert!(!chunk.is_dirty());
        world
            .block_registry
            .get_puffkin_block(check.value.id)
            .ok_or("missing heart behavior")?
            .on_scheduled_tick(puffkin_core::block::OnScheduledTickArgs {
                world: &world,
                block: check.value,
                state_id: world.get_block_state_id(&check.position),
                position: &check.position,
            });
        assert!(world.is_block_tick_scheduled(&pos, check.value));
        assert!(
            chunk.is_dirty(),
            "the retry must supersede the empty snapshot"
        );
        let saved = chunk.to_pump_bytes()?;
        world.level.shutdown().await;
        (snapshot, saved)
    };

    let retried = ChunkData::from_bytes(&saved, chunk_pos)?;
    assert!(
        retried
            .block_ticks
            .is_scheduled(pos, &Block::CREAKING_HEART)
    );
    for chunk in [drained, retried] {
        let folder = tempfile::tempdir()?;
        let world = crate::test_support::world(&folder);
        world
            .level
            .loaded_chunks
            .insert(chunk_pos, std::sync::Arc::new(chunk));
        world
            .forced_chunks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(chunk_pos);
        world.update_active_chunks();
        load_entities(&world, chunk_pos);
        let neighbor = ChunkData::empty_sync(1, 0);
        neighbor.set_block_absolute_y(0, 64, 8, log);
        world
            .level
            .loaded_chunks
            .insert(pos.east().chunk_position(), neighbor);
        for _ in 0..20 {
            world.tick_chunks();
        }
        let state = CreakingHeartLikeProperties::from_state_id(world.get_block_state_id(&pos));
        assert_eq!(state.creaking_heart_state, CreakingHeartState::Dormant);
        world.level.shutdown().await;
    }
    Ok(())
}

#[tokio::test]
async fn block_entities_without_their_block_tick_without_a_panic()
-> Result<(), Box<dyn std::error::Error>> {
    use puffkin_core::block::entities::{BlockEntity, crafter::CrafterBlockEntity};
    use std::sync::atomic::Ordering;

    let folder = tempfile::tempdir()?;
    let world = crate::test_support::world(&folder);
    let pos = BlockPos::new(8, 64, 8);

    daylight_detector::update_signal_strength(&world, &pos);
    let crafter = CrafterBlockEntity::new(pos);
    crafter.crafting_ticks_remaining.store(1, Ordering::Relaxed);
    crafter.tick(&world);

    assert_eq!(world.get_block(&pos), &Block::AIR);
    world.level.shutdown().await;
    Ok(())
}

fn force_test_chunk(world: &puffkin_core::world::World) {
    let chunk = Vector2::new(0, 0);
    world.level.loaded_chunks.insert(
        chunk,
        puffkin_world::chunk::ChunkData::empty_sync(chunk.x, chunk.y),
    );
    world
        .forced_chunks
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(chunk);
}

#[tokio::test]
async fn mounted_wither_ticks_in_peaceful_only_if_its_vehicle_goes_first()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::test_support;
    use puffkin_core::entity::{Entity, EntityBase, r#type::from_type};
    use puffkin_data::{dimension::Dimension, entity::EntityType};
    use puffkin_mobs::boss::wither::WitherEntity;
    use puffkin_util::{Difficulty, math::vector3::Vector3};
    use std::{sync::Arc, sync::atomic::Ordering::Relaxed};

    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    force_test_chunk(&world);
    let position = Vector3::new(8.5, 194.0, 8.5);

    for vehicle_first in [true, false] {
        world.set_difficulty(Difficulty::Normal);
        let boat = from_type(&EntityType::OAK_BOAT, position, &world, Uuid::new_v4());
        let wither = WitherEntity::new(Entity::new(world.clone(), position, &EntityType::WITHER));
        wither.set_invulnerable_ticks(1);
        let passenger: Arc<dyn EntityBase> = wither.clone();
        let entrants = if vehicle_first {
            [&boat, &passenger]
        } else {
            [&passenger, &boat]
        };
        for entrant in entrants {
            assert!(world.spawn_entity(entrant.clone()));
        }
        assert!(
            boat.get_entity()
                .add_passenger_forced(boat.clone(), passenger)
        );

        world.set_difficulty(Difficulty::Peaceful);
        server.tick();

        let base = wither.get_entity();
        assert_eq!(
            wither.get_invulnerable_ticks(),
            i32::from(!vehicle_first),
            "the Wither should finish charging only when its vehicle ticks first"
        );
        assert_eq!(
            base.tick_count.load(Relaxed),
            if vehicle_first { 2 } else { 1 }
        );
        assert!(world.get_entity_by_id(base.entity_id).is_none());
        world.remove_entity(boat.as_ref());
    }
    server.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn free_creaking_damage_listener_changes_the_island_plan()
-> Result<(), Box<dyn std::error::Error>> {
    use puffkin_config::world::EntityIslandsConfig;
    use puffkin_core::entity::{Entity, EntityBase};
    use puffkin_core::plugin::{
        BoxFuture, EventRwHandler, PluginManager,
        api::events::{
            EventPriority, block::block_physics::BlockPhysicsEvent,
            entity::entity_damage::EntityDamageEvent,
        },
    };
    use puffkin_data::entity::EntityType;
    use puffkin_mobs::mob::creaking::CreakingEntity;
    use puffkin_util::math::vector3::Vector3;
    use std::sync::Arc;

    struct Listener;
    impl EventRwHandler<BlockPhysicsEvent> for Listener {
        fn handle<'a>(
            &'a self,
            _server: &'a Arc<puffkin_core::server::Server>,
            _event: &'a mut BlockPhysicsEvent,
        ) -> BoxFuture<'a, ()> {
            Box::pin(std::future::ready(()))
        }
    }
    impl EventRwHandler<EntityDamageEvent> for Listener {
        fn handle<'a>(
            &'a self,
            _server: &'a Arc<puffkin_core::server::Server>,
            _event: &'a mut EntityDamageEvent,
        ) -> BoxFuture<'a, ()> {
            Box::pin(std::future::ready(()))
        }
    }

    let folder = tempfile::tempdir()?;
    let world = crate::test_support::world(&folder);
    let entities = (0..16)
        .map(|index| {
            let entity = Entity::new(
                world.clone(),
                Vector3::new(f64::from(index) * 256.0, 64.0, 0.0),
                if index == 0 {
                    &EntityType::CREAKING
                } else {
                    &EntityType::PIG
                },
            );
            if index == 0 {
                CreakingEntity::new(entity) as Arc<dyn EntityBase>
            } else {
                Arc::new(entity) as Arc<dyn EntityBase>
            }
        })
        .collect::<Vec<_>>();
    let tickable: Vec<_> = entities.iter().collect();
    let config = EntityIslandsConfig::default();
    let unrelated = PluginManager::new(Vec::new());
    unrelated.register_blocking::<BlockPhysicsEvent, _>(
        Arc::new(Listener),
        EventPriority::Normal,
        None,
    );
    let plan = world
        .plan_entity_islands(&unrelated, &config, &entities, &tickable, &[])
        .ok_or("separated free Creaking fixture must plan in parallel")?;
    assert!(plan.islands.len() > 1);
    let relevant = PluginManager::new(Vec::new());
    relevant.register_blocking::<EntityDamageEvent, _>(
        Arc::new(Listener),
        EventPriority::Normal,
        None,
    );
    assert!(
        world
            .plan_entity_islands(&relevant, &config, &entities, &tickable, &[])
            .is_none()
    );
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn idle_linked_creaking_connects_attackers_to_remote_heart_readers()
-> Result<(), Box<dyn std::error::Error>> {
    use puffkin_config::world::EntityIslandsConfig;
    use puffkin_core::entity::{Entity, EntityBase};
    use puffkin_core::plugin::PluginManager;
    use puffkin_data::entity::EntityType;
    use puffkin_mobs::mob::creaking::CreakingEntity;
    use puffkin_util::math::vector3::Vector3;
    use std::sync::Arc;

    let folder = tempfile::tempdir()?;
    let world = crate::test_support::world(&folder);
    let position = Vector3::new(0.5, 64.0, 0.5);
    let creaking = CreakingEntity::new(Entity::new(world.clone(), position, &EntityType::CREAKING));
    let mut entities = (0..16)
        .map(|index| {
            let x = match index {
                0 => position.x,
                1 => 50.5,
                _ => f64::from(index) * 256.0,
            };
            Arc::new(Entity::new(
                world.clone(),
                Vector3::new(x, position.y, position.z),
                &EntityType::PIG,
            )) as Arc<dyn EntityBase>
        })
        .collect::<Vec<_>>();
    entities.push(creaking.clone());
    // An idle protector can still be hit by the first ticking entity.
    let tickable: Vec<_> = entities[..16].iter().collect();
    let config = EntityIslandsConfig {
        unaudited_reach: 0.0,
        ..EntityIslandsConfig::default()
    };
    let plugins = PluginManager::new(Vec::new());
    let joined = || -> Result<bool, &'static str> {
        let plan = world
            .plan_entity_islands(&plugins, &config, &entities, &tickable, &[])
            .ok_or("fixture should have parallel islands")?;
        Ok(plan
            .islands
            .iter()
            .any(|island| island.contains(&0) && island.contains(&1)))
    };
    assert!(!joined()?);
    creaking.set_transient(BlockPos::new(30, 64, 0));
    assert!(joined()?);
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn suspended_creaking_releases_pending_home_ticket() -> Result<(), Box<dyn std::error::Error>>
{
    use puffkin_core::entity::{Entity, EntityBase, mob::Mob};
    use puffkin_data::entity::EntityType;
    use puffkin_mobs::mob::creaking::CreakingEntity;
    use puffkin_world::chunk::ChunkData;
    let folder = tempfile::tempdir()?;
    let world = crate::test_support::world(&folder);
    let pos = BlockPos::new(0, 64, 0);
    let chunk = pos.chunk_position();
    let home = BlockPos::new(32, 64, 0);
    world
        .level
        .loaded_chunks
        .insert(chunk, ChunkData::empty_sync(0, 0));
    world.level.mark_chunks_as_newly_watched(&[chunk]);
    let protector = CreakingEntity::new(Entity::new(
        world.clone(),
        pos.to_centered_f64(),
        &EntityType::CREAKING,
    ));
    protector.set_transient(home);
    let entities: [Arc<dyn EntityBase>; 1] = [protector.clone()];
    let mut active = rustc_hash::FxHashSet::default();
    active.insert(chunk);
    assert_eq!(world.tickable_entities(&entities, &active).len(), 1);
    assert!(!protector.prepare_mob_tick());
    assert!(world.level.is_chunk_retained(&home.chunk_position()));

    active.clear();
    let other_folder = tempfile::tempdir()?;
    let other = crate::test_support::world(&other_folder);
    assert!(other.tickable_entities(&entities, &active).is_empty());
    assert!(world.level.is_chunk_retained(&home.chunk_position()));
    other.level.shutdown().await;
    assert!(world.tickable_entities(&entities, &active).is_empty());
    assert!(world.level.is_chunk_retained(&chunk));
    assert!(!world.level.is_chunk_retained(&home.chunk_position()));

    active.insert(chunk);
    assert_eq!(world.tickable_entities(&entities, &active).len(), 1);
    assert!(!protector.prepare_mob_tick());
    assert!(world.level.is_chunk_retained(&home.chunk_position()));
    protector.release_chunk_tickets();
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn listener_collision_changes_in_ticking_chunks_invalidate_nearby_routes()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::test_support::world;
    use puffkin_core::entity::{
        Entity,
        ai::pathfinder::{Navigator, node::Node, path::Path},
    };
    use puffkin_data::entity::EntityType;
    use puffkin_mobs::passive::cow::CowEntity;
    use puffkin_util::math::{vector2::Vector2, vector3::Vector3};
    use puffkin_world::{chunk::ChunkData, world::BlockFlags};
    use std::sync::Arc;

    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    world
        .level_time
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .world_age = 21;
    let chunk = Vector2::new(0, 0);
    world
        .level
        .loaded_chunks
        .insert(chunk, ChunkData::empty_sync(0, 0));
    let cow = CowEntity::new(Entity::new(
        world.clone(),
        Vector3::new(0.5, 64.0, 0.5),
        &EntityType::COW,
    ));
    cow.mob_entity.set_no_ai(true);
    let mut route = Path::new(
        vec![
            Node::new(BlockPos::new(0, 64, 0)),
            Node::new(BlockPos::new(4, 64, 0)),
            Node::new(BlockPos::new(8, 64, 0)),
        ],
        BlockPos::new(8, 64, 0),
        true,
    );
    route.set_next_node_index(1);
    {
        let mut nav = cow
            .mob_entity
            .navigator
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *nav = Navigator::flying();
        nav.move_to_path(Some(route), 1.0, &cow.mob_entity.living_entity)
    };
    world.entities.store(Arc::new(vec![cow.clone()]));
    let next_node_index = || {
        cow.mob_entity
            .navigator
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_path()
            .map(Path::get_next_node_index)
    };
    let near = BlockPos::new(4, 64, 0);
    let flags = BlockFlags::NOTIFY_LISTENERS
        | BlockFlags::SKIP_BLOCK_ADDED_CALLBACK
        | BlockFlags::UPDATE_KNOWN_SHAPE;
    world.set_block_state(&near, Block::STONE.default_state.id, flags);
    assert_eq!(next_node_index(), Some(1));
    world
        .forced_chunks
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(chunk);
    world.update_active_chunks();
    world.set_block_state(&near, Block::DIRT.default_state.id, flags);
    world.set_block_state(
        &near,
        Block::AIR.default_state.id,
        flags & !BlockFlags::NOTIFY_LISTENERS,
    );
    world.set_block_state(
        &BlockPos::new(15, 64, 0),
        Block::STONE.default_state.id,
        flags,
    );
    assert_eq!(next_node_index(), Some(1));
    world.set_block_state(&near, Block::STONE.default_state.id, flags);
    let index = next_node_index();
    world.level.shutdown().await;
    assert_eq!(index, Some(0));
    assert!(cow.mob_entity.is_no_ai());
    Ok(())
}

#[tokio::test]
async fn unwatched_worldgen_entity_survives_unload() -> Result<(), Box<dyn std::error::Error>> {
    use crate::test_support::world as test_world;
    use puffkin_core::entity::{Entity, EntityBase};
    use puffkin_data::entity::EntityType;
    use puffkin_mobs::passive::cow::CowEntity;
    use puffkin_util::math::vector3::Vector3;

    let folder = tempfile::tempdir()?;
    let world = test_world(&folder);
    let cow = CowEntity::new(Entity::new(
        world.clone(),
        Vector3::new(352.5, 64.0, -43.5),
        &EntityType::COW,
    ));
    let pos = cow.get_entity().chunk_pos.load();
    let uuid = cow.get_entity().entity_uuid;
    world.spawn_entity_non_save(cow);
    *world.active_chunks.write().map_err(|_| "active chunks")? =
        std::sync::Arc::new(std::iter::once(pos).collect());
    assert!(world.entity_chunks_to_clean().is_empty());
    world.remove_entities_in_chunks([pos]).await;
    assert_eq!(world.entities.load().len(), 1);
    *world.active_chunks.write().map_err(|_| "active chunks")? = std::sync::Arc::default();

    let chunks = world.entity_chunks_to_clean();
    world.remove_entities_in_chunks(&chunks).await;
    world.level.clean_entity_chunks(&chunks);
    assert!(world.entities.load().is_empty());
    world.level.shutdown().await;

    let reopened = test_world(&folder);
    let chunk = reopened.level.get_entity_chunk(pos).await;
    let loaded = reopened.activate_entity_chunk(&chunk).unwrap_or_default();
    assert!(matches!(&loaded[..], [entity] if entity.get_entity().entity_uuid == uuid));
    reopened.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn watching_during_entity_unload_restores_mobs_once() -> Result<(), Box<dyn std::error::Error>>
{
    use crate::test_support::world as test_world;
    use puffkin_core::entity::{Entity, EntityBase};
    use puffkin_data::entity::EntityType;
    use puffkin_mobs::passive::cow::CowEntity;
    use puffkin_util::math::vector3::Vector3;

    let folder = tempfile::tempdir()?;
    let world = test_world(&folder);
    let cow = CowEntity::new(Entity::new(
        world.clone(),
        Vector3::new(0.5, 64.0, 0.5),
        &EntityType::COW,
    ));
    let pos = cow.get_entity().chunk_pos.load();
    let uuid = cow.get_entity().entity_uuid;
    world.spawn_entity_non_save(cow);

    let save = world.dimension_data_save_lock.lock().await;
    let mut unload = std::pin::pin!(world.remove_entities_in_chunks([pos]));
    assert!(futures::poll!(&mut unload).is_pending());
    assert!(
        world
            .entities
            .load()
            .iter()
            .any(|e| e.get_entity().entity_uuid == uuid)
    );
    drop(save);

    // Pause the unload at the first read of the uncached entity chunk.
    assert!(futures::poll!(&mut unload).is_pending());
    world.level.mark_chunks_as_newly_watched(&[pos]);
    world.level.spawn_entity_generation(pos);
    let chunk = world
        .level
        .get_entity_chunk_sync(&pos)
        .ok_or("missing chunk")?;
    world.activate_entity_chunk(&chunk);
    unload.await;

    assert!(
        matches!(&world.entities.load()[..], [entity] if entity.get_entity().entity_uuid == uuid)
    );
    assert!(world.activate_entity_chunk(&chunk).is_none());
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn repeated_entity_unload_preserves_saved_records() -> Result<(), Box<dyn std::error::Error>>
{
    use crate::test_support::world as test_world;
    use puffkin_core::entity::{Entity, EntityBase};
    use puffkin_data::entity::EntityType;
    use puffkin_mobs::passive::cow::CowEntity;
    use puffkin_util::math::{vector2::Vector2, vector3::Vector3};
    use std::sync::Arc;

    let folder = tempfile::tempdir()?;
    let world = test_world(&folder);
    let pos = Vector2::new(0, 0);
    world.level.mark_chunks_as_newly_watched(&[pos]);
    let chunk = world.level.get_entity_chunk(pos).await;
    assert!(world.activate_entity_chunk(&chunk).is_some());
    let cow = CowEntity::new(Entity::new(
        world.clone(),
        Vector3::new(0.5, 64.0, 0.5),
        &EntityType::COW,
    ));
    let uuid = cow.get_entity().entity_uuid;
    world.entities.store(Arc::new(vec![cow]));

    let unwatched = world.level.mark_chunks_as_not_watched([pos]);
    assert_eq!(unwatched, [pos]);
    world.remove_entities_in_chunks(&unwatched).await;
    world.level.clean_entity_chunks(&unwatched);

    // The writer cannot evict the chunk before this synchronous sweep.
    let cached = world.level.clean_memory();
    assert!(cached.contains(&pos));
    world.remove_entities_in_chunks(&cached).await;
    world.level.clean_entity_chunks(&cached);
    world.level.shutdown().await;

    let reopened = test_world(&folder);
    let saved = reopened.level.get_entity_chunk(pos).await;
    let preserved = {
        let records = saved
            .data
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        matches!(&records[..], [record] if record.get_uuid("UUID") == Some(uuid))
    };
    reopened.level.shutdown().await;

    assert!(preserved);
    Ok(())
}

#[tokio::test]
async fn removal_clears_brain_memories_after_unload_serialization()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::test_support::world;
    use puffkin_core::entity::{
        Entity, EntityBase, RemovalReason,
        ai::brain::memory::{GlobalPos, types},
    };
    use puffkin_data::{dimension::Dimension, entity::EntityType};
    use puffkin_mobs::passive::cow::CowEntity;
    use puffkin_util::math::{vector2::Vector2, vector3::Vector3};
    use std::sync::Arc;
    for unload in [false, true] {
        let folder = tempfile::tempdir()?;
        let world = world(&folder);
        let cow = CowEntity::new(Entity::new(
            world.clone(),
            Vector3::new(0.5, 64.0, 0.5),
            &EntityType::COW,
        ));
        cow.mob_entity.with_brain(cow.as_ref(), |brain| {
            brain.register_memory(types::HOME.id());
            brain.set(
                types::HOME,
                GlobalPos::new(&Dimension::OVERWORLD, BlockPos::new(3, 64, 4)),
            );
        });
        world.entities.store(Arc::new(vec![cow.clone()]));
        if unload {
            world.remove_entities_in_chunks([Vector2::new(0, 0)]).await;
            let chunk = world.level.get_entity_chunk(Vector2::new(0, 0)).await;
            let saved_home = {
                let records = chunk
                    .data
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                records
                    .first()
                    .and_then(|record| record.get_compound("Brain"))
                    .and_then(|brain| brain.get_compound("memories"))
                    .is_some_and(|memories| memories.get(types::HOME.id().name()).is_some())
            };
            assert!(saved_home);
            assert!(cow.get_entity().removal_reason.load() == Some(RemovalReason::UnloadedToChunk));
            cow.get_entity().remove();
            assert!(cow.get_entity().removal_reason.load() == Some(RemovalReason::UnloadedToChunk));
        } else {
            cow.get_entity().remove();
        }
        let retained_memory = cow.mob_entity.with_brain(cow.as_ref(), |brain| {
            brain.has_memory_value(types::HOME.id())
        });
        assert!(!retained_memory);
        assert!(cow.get_entity().is_removed());
        assert!(world.get_entity_by_id(cow.get_entity().entity_id).is_none());
        world.level.shutdown().await;
    }
    Ok(())
}

#[tokio::test]
async fn removing_a_wither_clears_its_bossbar_registration_without_dropping_loot()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::test_support::world;
    use puffkin_core::entity::{Entity, EntityBase};
    use puffkin_data::entity::EntityType;
    use puffkin_mobs::boss::wither::WitherEntity;
    use puffkin_util::math::vector3::Vector3;
    use std::sync::Arc;
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let wither = WitherEntity::new(Entity::new(
        world.clone(),
        Vector3::new(0.0, 64.0, 0.0),
        &EntityType::WITHER,
    ));
    wither
        .bossbar_players
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .push(std::sync::Weak::new());
    world.entities.store(Arc::new(vec![wither.clone()]));
    wither.get_entity().remove();
    let empty = wither
        .bossbar_players
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .is_empty();
    let no_entities = world.entities.load().is_empty();
    world.level.shutdown().await;
    assert!(empty);
    assert!(no_entities);
    Ok(())
}

#[tokio::test]
async fn autosave_writes_loaded_entities_to_disk() -> Result<(), Box<dyn std::error::Error>> {
    use crate::test_support::world as test_world;
    use puffkin_core::entity::{Entity, EntityBase};
    use puffkin_data::entity::EntityType;
    use puffkin_mobs::passive::cow::CowEntity;
    use puffkin_util::math::vector3::Vector3;

    let folder = tempfile::tempdir()?;
    let world = test_world(&folder);
    let pos = Vector2::new(0, 0);
    world.level.mark_chunks_as_newly_watched(&[pos]);
    let chunk = world.level.get_entity_chunk(pos).await;
    assert!(world.activate_entity_chunk(&chunk).is_some());
    let cow = CowEntity::new(Entity::new(
        world.clone(),
        Vector3::new(0.5, 64.0, 0.5),
        &EntityType::COW,
    ));
    let uuid = cow.get_entity().entity_uuid;
    world.spawn_entity_non_save(cow);

    world
        .level_time
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .world_age = world.level.autosave_ticks as i64 - 1;
    world.tick_environment();
    wait_until(std::time::Duration::from_secs(5), || {
        let records = chunk
            .data
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        !records.is_empty() && !chunk.is_dirty()
    })
    .await?;
    world.level.flush_all_regions().await;

    // The first world is still open, as after a crash.
    let reopened = test_world(&folder);
    let saved = reopened.level.get_entity_chunk(pos).await;
    let saved_uuids: Vec<_> = saved
        .data
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .map(|record| record.get_uuid("UUID"))
        .collect();
    reopened.level.shutdown().await;
    world.level.shutdown().await;
    assert_eq!(saved_uuids, [Some(uuid)]);
    Ok(())
}

#[tokio::test]
async fn delayed_chest_removal_preserves_the_replacement_inventory()
-> Result<(), Box<dyn std::error::Error>> {
    use puffkin_core::block::entities::{BlockEntity, chest::ChestBlockEntity};
    use puffkin_data::{item::Item, item_stack::ItemStack};
    use puffkin_inventory::Inventory;
    use puffkin_world::{chunk::ChunkData, world::BlockFlags};

    let folder = tempfile::tempdir()?;
    let world = crate::test_support::world(&folder);
    let pos = BlockPos::new(8, 64, 8);
    let chunk = ChunkData::empty_sync(0, 0);
    world
        .level
        .loaded_chunks
        .insert(pos.chunk_position(), chunk.clone());
    let copper = Block::COPPER_CHEST.default_state.id;
    let flags = BlockFlags::NOTIFY_ALL;
    world.set_block_state(&pos, Block::CHEST.default_state.id, flags);
    let change = world
        .write_block_state_if(&pos, copper, |_| true)
        .ok_or("missing chunk")?;

    // A second placement completes before the first write runs its removal callbacks.
    world.set_block_state(&pos, Block::AIR.default_state.id, flags);
    world.set_block_state(&pos, copper, flags);
    let replacement = Arc::new(ChestBlockEntity::new(pos));
    replacement.set_stack(0, ItemStack::new(5, &Item::DIAMOND));
    world.add_block_entity(replacement);
    world.on_block_state_set(&pos, change, copper, flags);

    let live = world
        .get_live_block_entity(&pos)
        .ok_or("missing replacement")?;
    assert_eq!(
        live.get_inventory()
            .ok_or("missing inventory")?
            .get_stack(0)
            .item_count,
        5
    );
    let saved = chunk
        .pending_block_entities
        .lock()
        .unwrap()
        .get(&pos)
        .cloned()
        .ok_or("missing saved chest")?;
    assert_eq!(
        ChestBlockEntity::from_nbt(&saved, pos)
            .get_stack(0)
            .item_count,
        5
    );
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn delayed_removal_does_not_retire_a_new_heart() -> Result<(), Box<dyn std::error::Error>> {
    use puffkin_core::block::entities::creaking_heart::CreakingHeartBlockEntity;
    use puffkin_world::{chunk::ChunkData, world::BlockFlags};

    let folder = tempfile::tempdir()?;
    let world = crate::test_support::world(&folder);
    let position = BlockPos::new(8, 64, 8);
    let chunk_pos = position.chunk_position();
    let chunk = ChunkData::empty_sync(chunk_pos.x, chunk_pos.y);
    world.level.loaded_chunks.insert(chunk_pos, chunk);
    let heart = Block::CREAKING_HEART.default_state.id;
    let chest = Block::CHEST.default_state.id;
    world.set_block_state(&position, heart, BlockFlags::NOTIFY_ALL);
    let original = world
        .get_block_entity(&position)
        .ok_or("missing original heart")?;
    let replaced = world
        .write_block_state_if(&position, chest, |_| true)
        .ok_or("missing fixture chunk")?;
    assert_eq!(replaced.previous, heart);
    assert!(!world.block_entities.contains_key(&chunk_pos));
    assert_eq!(
        world.set_block_state(&position, heart, BlockFlags::NOTIFY_ALL),
        chest
    );
    let newest = world
        .get_block_entity(&position)
        .ok_or("missing new heart")?;
    world.on_block_state_set(&position, replaced, chest, BlockFlags::NOTIFY_ALL);
    let newest = newest
        .as_any()
        .downcast_ref::<CreakingHeartBlockEntity>()
        .ok_or("wrong new type")?;
    assert!(newest.destroy_protector(&world, None, None, None));
    let original = original
        .as_any()
        .downcast_ref::<CreakingHeartBlockEntity>()
        .ok_or("wrong original type")?;
    assert!(!original.destroy_protector(&world, None, None, None));
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn heart_replacement_keeps_the_updated_furnace_state()
-> Result<(), Box<dyn std::error::Error>> {
    use puffkin_data::block_properties::FurnaceLikeProperties;
    use puffkin_world::{chunk::ChunkData, world::BlockFlags};

    let folder = tempfile::tempdir()?;
    let world = crate::test_support::world(&folder);
    let pos = BlockPos::new(8, 64, 8);
    let chunk = ChunkData::empty_sync(0, 0);
    world
        .level
        .loaded_chunks
        .insert(pos.chunk_position(), chunk.clone());
    world.set_block_state(
        &pos,
        Block::CREAKING_HEART.default_state.id,
        BlockFlags::NOTIFY_ALL,
    );
    let detached = world.get_block_entity(&pos).ok_or("missing heart")?;
    let furnace = Block::FURNACE.default_state.id;
    let change = world
        .write_block_state_if(&pos, furnace, |_| true)
        .ok_or("missing chunk")?;
    let mut props = FurnaceLikeProperties::from_state_id(furnace);
    props.lit = true;
    let lit = props.to_state_id(&Block::FURNACE);
    world.set_block_state(&pos, lit, BlockFlags::NOTIFY_ALL);
    world.on_block_state_set(&pos, change, furnace, BlockFlags::NOTIFY_ALL);
    assert_eq!(world.get_block_state_id(&pos), lit);
    let placed = world.get_live_block_entity(&pos).ok_or("missing furnace")?;
    assert_eq!(placed.resource_location(), "minecraft:furnace");

    // A late migration snapshot must not restore the removed heart.
    world.update_block_entity(&detached);
    assert!(
        chunk
            .pending_block_entities
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&pos)
            .is_none_or(|nbt| nbt.get_string("id") == Some(placed.resource_location()))
    );
    // A listener that placed a whole new furnace already initialized its inventory.
    world.set_block_state(
        &pos,
        Block::CREAKING_HEART.default_state.id,
        BlockFlags::NOTIFY_ALL,
    );
    let change = world
        .write_block_state_if(&pos, furnace, |_| true)
        .ok_or("missing chunk")?;
    world.set_block_state(&pos, Block::AIR.default_state.id, BlockFlags::NOTIFY_ALL);
    world.set_block_state(&pos, lit, BlockFlags::NOTIFY_ALL);
    let nested = world
        .get_live_block_entity(&pos)
        .ok_or("missing nested furnace")?;
    world.on_block_state_set(&pos, change, furnace, BlockFlags::NOTIFY_ALL);
    assert!(
        world
            .get_live_block_entity(&pos)
            .is_some_and(|live| std::sync::Arc::ptr_eq(&live, &nested))
    );
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn saved_moving_blocks_resume_in_the_block_ticking_ring()
-> Result<(), Box<dyn std::error::Error>> {
    use puffkin_nbt::compound::NbtCompound;
    use puffkin_world::chunk::ChunkData;

    // Vanilla creates the block entities of every loaded chunk, also in the ring.
    let folder = tempfile::tempdir()?;
    let world = crate::test_support::world(&folder);
    world
        .forced_chunks
        .lock()
        .map_err(|_| "forced chunks")?
        .insert(Vector2::new(0, 0));
    world.update_active_chunks();

    let pos = BlockPos::new(24, 64, 8);
    let chunk = ChunkData::empty_sync(1, 0);
    let mut nbt = NbtCompound::new();
    nbt.put_string("id", puffkin_core::world::PistonBlockEntity::ID.to_string());
    nbt.put_int("x", pos.0.x);
    nbt.put_int("y", pos.0.y);
    nbt.put_int("z", pos.0.z);
    chunk
        .pending_block_entities
        .lock()
        .map_err(|_| "block entities")?
        .insert(pos, nbt);
    world.level.insert_loaded_chunk(pos.chunk_position(), chunk);
    world
        .level
        .set_block_state(&pos, Block::MOVING_PISTON.default_state.id);
    world.update_active_chunks();

    let active = world
        .active_chunks
        .read()
        .map_err(|_| "active chunks")?
        .clone();
    assert!(!active.contains(&pos.chunk_position()));
    assert!(world.block_entities_to_tick(&active).is_empty());
    wait_for_entities(&world, pos.chunk_position()).await?;
    assert!(world.block_entities_to_tick(&active).is_empty());
    world
        .level
        .get_tick_data(&mut puffkin_world::level::TickData::default(), &active);
    let ticking = world.block_entities_to_tick(&active);
    assert_eq!(ticking.len(), 1);
    assert_eq!(ticking[0].get_position(), pos);
    for _ in 0..3 {
        let ticking = world.block_entities_to_tick(&active);
        world.moving_blocks.tick(&world, ticking.iter().collect());
    }
    assert_ne!(world.get_block(&pos), &Block::MOVING_PISTON);
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn moving_block_keeps_its_entity_when_the_chunk_unloads()
-> Result<(), Box<dyn std::error::Error>> {
    use puffkin_core::world::PistonBlockEntity;
    use puffkin_data::BlockDirection;
    use puffkin_world::{chunk::ChunkData, world::BlockFlags};

    let folder = tempfile::tempdir()?;
    let world = crate::test_support::world(&folder);
    let pos = BlockPos::new(8, 64, 8);
    let chunk_pos = pos.chunk_position();
    let chunk = ChunkData::empty_sync(chunk_pos.x, chunk_pos.y);
    let stone = Block::STONE.default_state;
    let is_saved = || {
        chunk
            .pending_block_entities
            .lock()
            .is_ok_and(|saved| saved.contains_key(&pos))
    };

    world.level.insert_loaded_chunk(chunk_pos, chunk.clone());
    world
        .level
        .set_block_state(&pos, Block::MOVING_PISTON.default_state.id);
    let moving = PistonBlockEntity::new(pos, stone, BlockDirection::Up, true, false);
    moving.current_progress.store(1.0);
    world.add_block_entity(Arc::new(moving));

    // The chunk unloads while the final state is worked out.
    assert!(
        world
            .finish_moving_block(&pos, || {
                world.level.loaded_chunks.remove(&chunk_pos);
                (stone.id, BlockFlags::NOTIFY_ALL)
            })
            .is_none()
    );
    world.sync_block_entities_to_chunk(&chunk, true);
    assert!(is_saved(), "the saved moving block lost its entity");

    world.level.insert_loaded_chunk(chunk_pos, chunk.clone());
    world.restore_moving_blocks(chunk_pos);
    for _ in 0..3 {
        let live = world.get_live_block_entity(&pos);
        world.moving_blocks.tick(&world, live.iter().collect());
    }
    assert_eq!(world.get_block(&pos), &Block::STONE);
    assert!(!is_saved());
    assert!(world.get_live_block_entity(&pos).is_none());
    assert!(world.moving_blocks.is_empty());
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn recovered_natural_heart_ticks_without_a_block_entity_lookup()
-> Result<(), Box<dyn std::error::Error>> {
    use puffkin_data::block_properties::{CreakingHeartLikeProperties, CreakingHeartState};
    use puffkin_nbt::Nbt;
    use puffkin_world::chunk::{
        ChunkData,
        format::anvil::{SingleChunkDataSerializer, WORLD_DATA_VERSION},
    };

    let folder = tempfile::tempdir()?;
    let world = crate::test_support::world(&folder);
    let chunk_pos = Vector2::new(0, 0);
    let position = BlockPos::new(8, 64, 8);
    let mut legacy = NbtCompound::new();
    legacy.put_int("DataVersion", WORLD_DATA_VERSION);
    legacy.put_int("xPos", chunk_pos.x);
    legacy.put_int("zPos", chunk_pos.y);
    legacy.put_int("yPos", 0);
    legacy.put_string("Status", "minecraft:full".to_string());
    let mut section = NbtCompound::new();
    section.put_int("Y", 4);
    legacy.put_list(
        "sections",
        vec![puffkin_nbt::tag::NbtTag::Compound(section)],
    );
    let chunk = ChunkData::from_bytes(&Nbt::from(legacy).write(), chunk_pos)?;
    let mut props = CreakingHeartLikeProperties::default(&Block::CREAKING_HEART);
    props.creaking_heart_state = CreakingHeartState::Dormant;
    props.natural = true;
    let state = props.to_state_id(&Block::CREAKING_HEART);
    chunk.set_block_absolute_y(8, 64, 8, state);
    let chunk = std::sync::Arc::new(chunk);
    assert!(
        chunk
            .pending_block_entities
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_empty()
    );
    world.level.loaded_chunks.insert(chunk_pos, chunk);
    assert_eq!(world.get_block_state_id(&position), state);
    assert_eq!(world.get_block(&position.up()), &Block::AIR);
    assert_eq!(world.get_block(&position.down()), &Block::AIR);

    world
        .forced_chunks
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(chunk_pos);
    world.update_active_chunks();
    let heart = world
        .block_entities
        .get(&chunk_pos)
        .and_then(|entities| entities.get(&position).cloned())
        .ok_or("migration must register the heart before any lookup")?;
    heart.tick(&world);
    heart.tick(&world);
    let updated = world.get_block_state_id(&position);
    assert_eq!(
        CreakingHeartLikeProperties::from_state_id(updated).creaking_heart_state,
        CreakingHeartState::Uprooted
    );
    world.level.shutdown().await;
    Ok(())
}
