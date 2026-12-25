use crate::test_support::{self, world};
use puffkin_blocks::redstone::bell::BellBlock;
use puffkin_core::block::common::bell::ring_bell;
use puffkin_core::block::entities::BlockEntity;
use puffkin_core::block::entities::bell::BellBlockEntity;
use puffkin_core::block::{BlockBehaviour, OnSyncedBlockEventArgs};
use puffkin_core::entity::EntityBase;
use puffkin_core::entity::ai::brain::memory::types;
use puffkin_core::world::{BlockInteraction, Explosion};
use puffkin_data::Block;
use puffkin_data::block_properties::HorizontalFacing;
use puffkin_data::dimension::Dimension;
use puffkin_data::effect::StatusEffect;
use puffkin_data::entity::EntityType;
use puffkin_data::game_rules::{GameRule, GameRuleValue};
use puffkin_data::packet::CURRENT_MC_VERSION;
use puffkin_protocol::MultiVersionJavaPacket;
use puffkin_protocol::java::client::play::{CBlockEvent, CKeepAlive};
use puffkin_protocol::java::packet_decoder::TCPNetworkDecoder;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector2::Vector2;
use puffkin_util::math::vector3::Vector3;
use puffkin_world::chunk::ChunkData;
use puffkin_world::cylindrical_chunk_iterator::Cylindrical;
use puffkin_world::world::BlockFlags;
use std::sync::Arc;
use tokio::io::BufReader;
use uuid::Uuid;

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn breeze_burst_sends_one_bell_event_when_mob_griefing_is_enabled() -> TestResult {
    use crate::test_support::read_java_packets_through_marker;

    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let pos = BlockPos::new(8, 64, 8);
    world
        .level
        .loaded_chunks
        .insert(pos.chunk_position(), ChunkData::empty_sync(0, 0));
    *world.active_chunks.write().map_err(|_| "active chunks")? =
        Arc::new(std::iter::once(pos.chunk_position()).collect());
    world.set_block_state(&pos, Block::BELL.default_state.id, BlockFlags::empty());
    let bell = Arc::new(BellBlockEntity::new(pos));
    world.add_block_entity(bell.clone());

    let (viewer, peer) = test_support::java_sound_recipient(&server, &world, "BellViewer")?;
    viewer.get_entity().set_pos(Vector3::new(8.5, 64.0, 15.0));
    viewer.watched_section.store(Cylindrical::new(
        pos.chunk_position(),
        std::num::NonZeroU8::new(8).ok_or("Missing view distance")?,
    ));
    let client = viewer.client.java().ok_or("Missing Java client")?;
    let mut decoder = TCPNetworkDecoder::new(BufReader::new(peer));
    let center = Vector3::new(9.1, 64.1, 8.5);
    let charge = puffkin_core::entity::r#type::from_type(
        &EntityType::BREEZE_WIND_CHARGE,
        center,
        &world,
        Uuid::new_v4(),
    );
    let burst =
        Explosion::new(3.0, center, BlockInteraction::TriggerBlock).with_source(charge.as_ref());

    for (marker, enabled) in [(1, false), (2, true)] {
        assert!(world.set_game_rule(&GameRule::MobGriefing, GameRuleValue::Bool(enabled)));
        assert!(!bell.ringing.load());
        burst.explode(&world);
        world.flush_synced_block_events();
        assert_eq!(bell.ringing.load(), enabled);
        assert!(client.try_send_packet(&CKeepAlive::new(marker)));
        let packets =
            read_java_packets_through_marker(&mut decoder, CURRENT_MC_VERSION, marker).await?;
        let bell_events = packets
            .iter()
            .filter(|packet| packet.id == CBlockEvent::to_id(CURRENT_MC_VERSION))
            .count();
        assert_eq!(bell_events, usize::from(enabled));
    }

    server.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn block_event_reaches_players_within_64_blocks_only() -> TestResult {
    use crate::test_support::read_java_packets_through_marker;

    // Vanilla `runBlockEvents` sends to players within 64 blocks, not to chunk viewers.
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let pos = BlockPos::new(8, 64, 8);
    world
        .level
        .loaded_chunks
        .insert(pos.chunk_position(), ChunkData::empty_sync(0, 0));
    *world.active_chunks.write().map_err(|_| "active chunks")? =
        Arc::new(std::iter::once(pos.chunk_position()).collect());
    world.set_block_state(&pos, Block::BELL.default_state.id, BlockFlags::empty());
    world.add_block_entity(Arc::new(BellBlockEntity::new(pos)));

    let mut viewers = Vec::new();
    for (name, x) in [("NearViewer", 8.0 + 63.5), ("FarViewer", 8.0 + 64.5)] {
        let (viewer, peer) = test_support::java_sound_recipient(&server, &world, name)?;
        viewer.get_entity().set_pos(Vector3::new(x, 64.0, 8.0));
        viewer.watched_section.store(Cylindrical::new(
            pos.chunk_position(),
            std::num::NonZeroU8::new(8).ok_or("Missing view distance")?,
        ));
        viewers.push((viewer, TCPNetworkDecoder::new(BufReader::new(peer))));
    }

    world.add_synced_block_event(pos, &Block::BELL, BellBlockEntity::EVENT_RING, 2);
    world.flush_synced_block_events();
    for ((viewer, decoder), expected) in viewers.iter_mut().zip([1, 0]) {
        let client = viewer.client.java().ok_or("Missing Java client")?;
        assert!(client.try_send_packet(&CKeepAlive::new(1)));
        let packets = read_java_packets_through_marker(decoder, CURRENT_MC_VERSION, 1).await?;
        let bell_events = packets
            .iter()
            .filter(|packet| packet.id == CBlockEvent::to_id(CURRENT_MC_VERSION))
            .count();
        assert_eq!(bell_events, expected);
    }

    server.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn bell_ring_syncs_event_sets_villager_memory_and_glows_raiders() -> TestResult {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    for chunk_x in -3..=3 {
        for chunk_z in -3..=3 {
            world.level.loaded_chunks.insert(
                Vector2::new(chunk_x, chunk_z),
                ChunkData::empty_sync(chunk_x, chunk_z),
            );
        }
    }
    *world.active_chunks.write().map_err(|_| "active chunks")? = Arc::new(
        (-3..=3)
            .flat_map(|x| (-3..=3).map(move |z| Vector2::new(x, z)))
            .collect(),
    );

    let pos = BlockPos::new(0, 64, 0);
    world.set_block_state(&pos, Block::BELL.default_state.id, BlockFlags::NOTIFY_ALL);
    let bell = Arc::new(BellBlockEntity::new(pos));
    world.add_block_entity(bell.clone());

    let near_raider = puffkin_core::entity::r#type::from_type(
        &EntityType::PILLAGER,
        Vector3::new(10.5, 64.0, 0.5),
        &world,
        Uuid::new_v4(),
    );
    let far_raider = puffkin_core::entity::r#type::from_type(
        &EntityType::PILLAGER,
        Vector3::new(40.5, 64.0, 0.5),
        &world,
        Uuid::new_v4(),
    );
    let boundary_raider = puffkin_core::entity::r#type::from_type(
        &EntityType::PILLAGER,
        Vector3::new(48.5, 64.5, 0.5),
        &world,
        Uuid::new_v4(),
    );
    let villager = puffkin_core::entity::r#type::from_type(
        &EntityType::VILLAGER,
        Vector3::new(5.5, 64.0, 0.5),
        &world,
        Uuid::new_v4(),
    );
    world.add_entity_silent(near_raider.clone());
    world.add_entity_silent(far_raider.clone());
    world.add_entity_silent(boundary_raider.clone());
    world.add_entity_silent(villager.clone());

    assert!(ring_bell(pos, &world, Some(HorizontalFacing::East), None));
    assert!(bell.ringing.load());
    assert_eq!(bell.last_side_hit.load(), Some(HorizontalFacing::East));

    // Unknown event type must be rejected; ring event must succeed.
    assert!(!BellBlock.on_synced_block_event(OnSyncedBlockEventArgs {
        world: &world,
        block: &Block::BELL,
        position: &pos,
        r#type: 2,
        data: 0,
    }));

    world.flush_synced_block_events();
    assert!(bell.raiders_hear_bell());

    let villager_mob = villager.get_mob().ok_or("villager is not a mob")?;
    assert!(
        villager_mob
            .get_mob_entity()
            .brain_has_memory_value(types::HEARD_BELL_TIME.id())
    );

    // 5 ticks to begin resonation, then 41 ticks to reach 40 and apply Glowing.
    for _ in 0..46 {
        bell.tick(&world);
    }

    for raider in [&near_raider, &far_raider] {
        let living = raider.get_living_entity().ok_or("raider not living")?;
        let effect = living
            .get_effect(&StatusEffect::GLOWING)
            .ok_or("raider did not receive Glowing")?;
        assert_eq!(effect.duration, BellBlockEntity::HIGHLIGHT_RAIDERS_TICKS);
    }
    assert!(
        boundary_raider
            .get_living_entity()
            .ok_or("boundary raider not living")?
            .get_effect(&StatusEffect::GLOWING)
            .is_none(),
        "raider at exact 48.0 distance must be excluded"
    );

    world.level.shutdown().await;
    Ok(())
}
