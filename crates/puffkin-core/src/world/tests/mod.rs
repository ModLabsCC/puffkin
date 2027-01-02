#[tokio::test]
async fn gateway_result_only_completes_the_original_use() -> Result<(), Box<dyn std::error::Error>>
{
    use crate::test_support;
    use crate::{
        block::entities::end_gateway::EndGatewayBlockEntity,
        entity::{EntityBase, r#type::from_type},
        world::portal::PortalType,
    };
    use puffkin_data::{dimension::Dimension, entity::EntityType};
    use puffkin_world::chunk::ChunkData;
    use std::sync::atomic::Ordering;

    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let entry = BlockPos::new(2, 64, 2);
    let exit = entry.add(6, 0, 0);
    world
        .level
        .loaded_chunks
        .insert(entry.chunk_position(), ChunkData::empty_sync(0, 0));
    let gateway = Arc::new(EndGatewayBlockEntity::new(entry));
    gateway.set_exit_position(exit, true);
    world.add_block_entity(gateway);
    let cow = from_type(&EntityType::COW, entry.to_f64(), &world, Uuid::new_v4());
    assert!(world.add_entity_silent(cow.clone()));
    let entity = cow.get_entity();
    let enter = |caller: &dyn EntityBase| {
        let entity = caller.get_entity();
        entity.portal_cooldown.store(0, Ordering::Relaxed);
        assert!(entity.try_use_portal(caller, world.clone(), entry, PortalType::EndGateway));
        entity.base_tick(caller);
    };
    let wait_for_exit = async || {
        tokio::time::timeout(HANG_TIMEOUT, async {
            while world.pending_portal_teleports.is_empty() {
                tokio::task::yield_now().await;
            }
        })
        .await
    };
    enter(cow.as_ref());
    wait_for_exit().await?;
    entity.base_tick(cow.as_ref());
    world.drain_pending_portal_teleports();
    assert_eq!(entity.pos.load(), exit.to_f64());

    cow.teleport(entry.to_f64(), None, None, world.clone());
    enter(cow.as_ref());
    wait_for_exit().await?;
    let other = entry.add(0, 0, 5).to_f64();
    cow.teleport(other, None, None, world.clone());
    world.drain_pending_portal_teleports();
    assert_eq!(entity.pos.load(), other);

    let (player, _peer) = test_support::java_sound_recipient(&server, &world, "Gateway")?;
    player.get_entity().set_pos(entry.to_f64());
    enter(player.as_ref());
    wait_for_exit().await?;
    player.request_teleport(other, 0.0, 0.0);
    world.drain_pending_portal_teleports();
    assert_eq!(player.position(), other);

    // An old pearl result must not release a newer use of the same gateway.
    let pearl = from_type(
        &EntityType::ENDER_PEARL,
        entry.to_f64(),
        &world,
        Uuid::new_v4(),
    );
    assert!(world.add_entity_silent(pearl.clone()));
    enter(pearl.as_ref());
    wait_for_exit().await?;
    let stale = world.pending_portal_teleports.pop().ok_or("missing exit")?;
    enter(pearl.as_ref());
    wait_for_exit().await?;
    let latest = world
        .pending_portal_teleports
        .pop()
        .ok_or("missing second exit")?;
    world.pending_portal_teleports.push(stale);
    world.drain_pending_portal_teleports();
    assert_eq!(pearl.get_entity().pos.load(), entry.to_f64());
    world.pending_portal_teleports.push(latest);
    world.drain_pending_portal_teleports();
    assert_eq!(pearl.get_entity().pos.load(), exit.to_f64());
    Ok(())
}

#[test]
fn will_tick_this_tick_sees_only_ticks_not_run_yet() {
    // Vanilla `willTickThisTick`: ticks of this tick that haven't run, not the ones that
    // already did.
    let tick = |x| puffkin_world::tick::OrderedTick {
        trigger_tick: 1,
        priority: puffkin_world::tick::TickPriority::Normal,
        sub_tick_order: 0,
        position: BlockPos::new(x, 0, 0),
        value: &Block::REPEATER,
    };
    let pos = |x| BlockPos::new(x, 0, 0);
    let repeater = Block::REPEATER.id;
    let mut buffer = vec![tick(1), tick(2), tick(3)];
    let mut this_tick = super::BlockTicksThisTick::default();
    this_tick.start(&mut buffer);
    assert!(this_tick.contains(pos(1), repeater));
    assert_eq!(this_tick.next().map(|t| t.0), Some(pos(1)));
    assert!(!this_tick.contains(pos(1), repeater));
    assert!(this_tick.contains(pos(2), repeater));
    assert!(!this_tick.contains(pos(2), Block::OBSERVER.id));
    assert_eq!(this_tick.next().map(|t| t.0), Some(pos(2)));
    assert!(!this_tick.contains(pos(2), repeater));
    assert!(this_tick.contains(pos(3), repeater));
    this_tick.finish(&mut buffer);
    assert!(!this_tick.contains(pos(3), repeater));
    assert_eq!(buffer.len(), 3);
}

use crate::test_support::{HANG_TIMEOUT, set_test_ticket, wait_until};
use puffkin_data::{
    Block,
    block_properties::{ChestLikeProperties, ChestType, HorizontalFacing},
};
use puffkin_nbt::compound::NbtCompound;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector2::Vector2;
use puffkin_world::chunk::io::Dirtiable;
use uuid::Uuid;

use super::{
    NaturalSpawnChunkCache, bedrock_block_breaking_rate, bedrock_chest_block_actor,
    merge_entity_records, natural_spawn_chunk_count, spawn_list_for_tick, take_missing,
};

use crate::{
    plugin::{BoxFuture, EventRwHandler},
    server::Server,
};
use puffkin_protocol::{java::client::play::Property, ser::NetworkReadExt};
use std::collections::HashMap;
use std::sync::Arc;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn java_login_skips_a_departed_player_from_its_snapshot()
-> Result<(), Box<dyn std::error::Error>> {
    use super::World;
    use crate::test_support;
    use puffkin_data::{dimension::Dimension, packet::CURRENT_MC_VERSION};
    use puffkin_protocol::{
        java::{
            client::play::{CKeepAlive, CPlayerInfoUpdate, CRemovePlayerInfo},
            packet_decoder::TCPNetworkDecoder,
        },
        packet::MultiVersionJavaPacket,
    };

    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let (departing, _departing_peer) =
        test_support::java_sound_recipient(&server, &world, "Departing")?;
    let (remaining, _remaining_peer) =
        test_support::java_sound_recipient(&server, &world, "Remaining")?;
    let (joining, peer) = test_support::java_sound_recipient(&server, &world, "Joining")?;
    let client = joining.client.java().ok_or("missing Java client")?;
    let mut decoder = TCPNetworkDecoder::new(tokio::io::BufReader::new(peer));

    let snapshot = [departing.clone(), remaining.clone()];
    assert!(world.remove_player(&departing, true).await.is_some());
    World::enqueue_java_player_list_snapshot(&server, client, &snapshot, false);
    let marker = 1234;
    assert!(client.try_send_packet(&CKeepAlive::new(marker)));
    let packets =
        test_support::read_java_packets_through_marker(&mut decoder, CURRENT_MC_VERSION, marker)
            .await?;

    let remove_id = CRemovePlayerInfo::to_id(CURRENT_MC_VERSION);
    let add_id = CPlayerInfoUpdate::to_id(CURRENT_MC_VERSION);
    let mut list_packets = packets
        .iter()
        .filter(|packet| packet.id == remove_id || packet.id == add_id);
    let removal = list_packets.next().ok_or("missing removal")?;
    assert_eq!(removal.id, remove_id);
    let mut removal = removal.payload.as_ref();
    assert_eq!(removal.get_var_int()?.0, 1);
    assert_eq!(removal.get_uuid()?, departing.gameprofile.id);
    let addition = list_packets.next().ok_or("missing login snapshot")?;
    assert_eq!(addition.id, add_id);
    let mut addition = addition.payload.as_ref();
    let _flags = addition.get_u8()?;
    assert_eq!(addition.get_var_int()?.0, 1);
    assert_eq!(addition.get_uuid()?, remaining.gameprofile.id);
    assert!(list_packets.next().is_none());
    Ok(())
}

/// What the client was last told about each attribute of its own player.
fn own_attributes(
    packets: &[puffkin_protocol::RawPacket],
    player: &crate::entity::player::Player,
) -> Result<HashMap<i32, Property>, Box<dyn std::error::Error>> {
    use puffkin_data::packet::CURRENT_MC_VERSION;
    use puffkin_protocol::{
        ServerPacket, java::client::play::CUpdateAttributes, packet::MultiVersionJavaPacket,
    };

    let mut attributes = HashMap::new();
    for packet in packets
        .iter()
        .filter(|packet| packet.id == CUpdateAttributes::to_id(CURRENT_MC_VERSION))
    {
        let update = CUpdateAttributes::read(&mut packet.payload.as_ref(), &CURRENT_MC_VERSION)?;
        if update.entity_id.0 == player.entity_id() {
            attributes.extend(update.properties.into_iter().map(|p| (p.id.0, p)));
        }
    }
    Ok(attributes)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn java_join_and_respawn_send_all_attributes() -> Result<(), Box<dyn std::error::Error>> {
    use crate::entity::attributes::{Modifier, ModifierOperation};
    use crate::test_support;
    use puffkin_data::{
        attributes::Attributes, dimension::Dimension, effect::StatusEffect,
        packet::CURRENT_MC_VERSION, potion::Effect,
    };
    use puffkin_protocol::java::{client::play::CKeepAlive, packet_decoder::TCPNetworkDecoder};

    const SPEED: i32 = Attributes::MOVEMENT_SPEED.id as i32;
    const SCALE: i32 = Attributes::SCALE.id as i32;

    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);

    let (saved, _saved_peer) = test_support::java_sound_recipient(&server, &world, "Saved")?;
    saved.living_entity.add_effect(Effect {
        effect_type: &StatusEffect::SPEED,
        duration: 600,
        amplifier: 1,
        ambient: false,
        show_particles: true,
        show_icon: true,
        blend: false,
    });
    saved
        .living_entity
        .set_attribute_base(&Attributes::SCALE, 2.0);
    let mut nbt = NbtCompound::new();
    saved.living_entity.write_living_nbt(&mut nbt);

    let (player, peer) = test_support::java_sound_recipient(&server, &world, "Rejoining")?;
    player.living_entity.read_living_nbt_non_mut(&nbt);
    let client = player.client.java().ok_or("missing Java client")?;
    let mut decoder = TCPNetworkDecoder::new(tokio::io::BufReader::new(peer));

    let join = async {
        world
            .spawn_java_player(&server.basic_config, &player, &server)
            .await;
        client.try_send_packet(&CKeepAlive::new(1));
        Ok(())
    };
    let ((), packets) = tokio::try_join!(
        join,
        test_support::read_java_packets_through_marker(&mut decoder, CURRENT_MC_VERSION, 1)
    )?;
    let attributes = own_attributes(&packets, &player)?;
    let [speed] = attributes[&SPEED].modifiers.as_slice() else {
        return Err("expected only the Speed modifier".into());
    };
    assert_eq!(speed.id, "minecraft:effect.speed");
    assert!((speed.amount - 0.4).abs() < 1e-6);
    assert!((attributes[&SCALE].value - 2.0).abs() < f64::EPSILON);

    // The client keeps only base values on a respawn, so the server must not keep more.
    player
        .living_entity
        .update_attribute(&Attributes::MOVEMENT_SPEED, |speed| {
            speed.add_or_replace_permanent_modifier(Modifier {
                id: "test:boost".to_string(),
                amount: 0.1,
                operation: ModifierOperation::Add,
            });
        });
    player.set_sprinting(true);
    let respawn = async {
        player.respawn().await;
        client.try_send_packet(&CKeepAlive::new(2));
        Ok(())
    };
    let ((), packets) = tokio::try_join!(
        respawn,
        test_support::read_java_packets_through_marker(&mut decoder, CURRENT_MC_VERSION, 2)
    )?;
    let attributes = own_attributes(&packets, &player)?;
    assert!(attributes[&SPEED].modifiers.is_empty());
    assert!((attributes[&SCALE].value - 2.0).abs() < f64::EPSILON);
    assert!(!player.living_entity.entity.is_sprinting());
    let speed = player
        .living_entity
        .get_attribute_value(&Attributes::MOVEMENT_SPEED);
    assert!((speed - 0.1).abs() < 1e-6);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tab_list_cleanup_keeps_a_reconnected_players_entry()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::test_support;
    use puffkin_data::{dimension::Dimension, packet::CURRENT_MC_VERSION};
    use puffkin_protocol::{
        java::{
            client::play::{CKeepAlive, CRemovePlayerInfo},
            packet_decoder::TCPNetworkDecoder,
        },
        packet::MultiVersionJavaPacket,
    };
    use puffkin_util::{GameMode, math::vector3::Vector3};

    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let (viewer, peer) = test_support::java_sound_recipient(&server, &world, "Viewer")?;
    let java = viewer.client.java().ok_or("missing Java client")?;
    let mut decoder = TCPNetworkDecoder::new(tokio::io::BufReader::new(peer));

    let spawn_player = || {
        server.spawn_simulated_player_with_persistence(
            &world,
            "Reconnect",
            Vector3::new(0.0, 64.0, 0.0),
            GameMode::Survival,
            true,
        )
    };
    let previous = spawn_player().await?;
    assert!(
        world
            .remove_player(previous.player(), false)
            .await
            .is_some()
    );
    let successor = spawn_player().await?;
    assert_eq!(
        previous.player().gameprofile.id,
        successor.player().gameprofile.id
    );
    world.broadcast_player_list_removal(previous.player());

    let marker = 2468;
    assert!(java.try_send_packet(&CKeepAlive::new(marker)));
    let packets =
        test_support::read_java_packets_through_marker(&mut decoder, CURRENT_MC_VERSION, marker)
            .await?;
    let remove_id = CRemovePlayerInfo::to_id(CURRENT_MC_VERSION);
    assert!(!packets.iter().any(|packet| packet.id == remove_id));
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bedrock_login_skips_a_departed_player_from_its_snapshot()
-> Result<(), Box<dyn std::error::Error>> {
    use super::{CPlayerList, World};
    use crate::test_support;
    use crate::{
        entity::player::Player,
        net::{ClientPlatform, GameProfile, PlayerConfig},
        test_support::{bedrock_client, bedrock_packets},
    };
    use puffkin_data::dimension::Dimension;
    use puffkin_protocol::{codec::var_uint::VarUInt, packet::Packet, serial::PacketRead};
    use puffkin_util::GameMode;

    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let mut players = Vec::new();
    for name in ["Departing", "Joining"] {
        let client = bedrock_client(&server).await?;
        let player = Arc::new(Player::new(
            Arc::new(ClientPlatform::Bedrock(client.clone())),
            GameProfile {
                id: Uuid::new_v4(),
                name: name.into(),
                properties: arc_swap::ArcSwap::default(),
                profile_actions: None,
            },
            PlayerConfig::default(),
            &world,
            GameMode::Survival,
        ));
        assert!(server.admit_player(&world, &player));
        players.push((client, player));
    }
    let [(_, departing), (client, _)] = players.as_slice() else {
        return Err("expected two Bedrock players".into());
    };
    server.initialize_scoreboard(departing);

    let id = departing.gameprofile.id;
    let list_actions = |packets: Vec<bytes::Bytes>| {
        packets
            .into_iter()
            .filter_map(|packet| {
                let mut payload = packet.as_ref();
                if VarUInt::read(&mut payload).ok()?.0 as i32 != CPlayerList::PACKET_ID {
                    return None;
                }
                let _count = VarUInt::read(&mut payload).ok()?;
                let (action, entry) = CPlayerList::read_entry_key(&mut payload)?;
                (entry == id).then_some(action)
            })
            .collect::<Vec<_>>()
    };

    let snapshot = departing.bedrock_player_list();
    World::enqueue_bedrock_player_list_entry(&server, client, departing, &snapshot);
    assert_eq!(
        list_actions(bedrock_packets(client).await),
        [CPlayerList::ACTION_ADD]
    );

    departing.set_tab_list_listed(false);
    World::enqueue_bedrock_player_list_entry(&server, client, departing, &snapshot);
    let hidden = departing.bedrock_tab_list_update();
    assert_eq!(
        list_actions(bedrock_packets(client).await),
        [CPlayerList::ACTION_REMOVE]
    );
    departing.set_tab_list_listed(true);
    World::enqueue_bedrock_player_list_entry(&server, client, departing, &hidden);
    assert_eq!(
        list_actions(bedrock_packets(client).await),
        [CPlayerList::ACTION_ADD]
    );

    assert!(world.remove_player(departing, true).await.is_some());
    World::enqueue_bedrock_player_list_entry(&server, client, departing, &snapshot);
    assert_eq!(
        list_actions(bedrock_packets(client).await),
        [CPlayerList::ACTION_REMOVE]
    );
    Ok(())
}

/// A packet that can't be written is left out, and players then miss a whole feature.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn joining_bedrock_players_learn_what_we_add_and_can_use_commands()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::{
        entity::{decoration::display::DisplayEntity, player::Player},
        net::{ClientPlatform, GameProfile, PlayerConfig, bedrock::built_in_pack::built_in_pack},
        test_support::{self, bedrock_client, bedrock_packets},
    };
    use puffkin_data::{
        Block,
        custom_block::{self, Definition, Pictures},
        custom_item,
        custom_mob::{self, BedrockLook},
        dimension::Dimension,
        entity::EntityType,
        item::Item,
    };
    use puffkin_protocol::{
        bedrock::client::{
            CActorPropertySchema, CAvailableActorIdentifiers, CItemRegistry, CStartGame,
        },
        codec::var_uint::VarUInt,
        packet::Packet,
        serial::PacketRead,
    };

    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let picture = Some(Box::from(&b"png"[..]));
    let pictures = Pictures {
        files: [("join_test:ore".into(), b"png"[..].into())].into(),
        sides: std::array::from_fn(|_| Some("join_test:ore".into())),
        variants: Vec::new(),
    };
    custom_item::add("join_test:ruby", &Item::EMERALD, Vec::new(), picture)?;
    let definition = Definition {
        pictures: Some(pictures),
        ..Definition::of(&Block::IRON_ORE)
    };
    let item = custom_item::add("join_test:ore", &Item::PAPER, Vec::new(), None)?;
    custom_block::add("join_test:ore", item, definition)?;
    let golem = custom_mob::Definition {
        bedrock_look: Some(BedrockLook {
            files: std::collections::BTreeMap::new(),
        }),
        ..custom_mob::Definition::of(&EntityType::COW)
    };
    custom_mob::add("join_test:golem", golem)?;
    let client = bedrock_client(&server).await?;
    client.built_in_pack.store(built_in_pack());
    let player = Arc::new(Player::new(
        Arc::new(ClientPlatform::Bedrock(client.clone())),
        GameProfile {
            id: Uuid::new_v4(),
            name: "Joining".into(),
            properties: arc_swap::ArcSwap::default(),
            profile_actions: None,
        },
        PlayerConfig::default(),
        &world,
        puffkin_util::GameMode::Survival,
    ));
    assert!(server.admit_player(&world, &player));
    // A world that somebody made alone without cheats
    server.level_info.rcu(|info| {
        let mut info = (**info).clone();
        info.allow_commands = false;
        info
    });
    let mut packets = Vec::new();
    // The queue doesn't hold all of them at once
    tokio::select! {
        () = world.spawn_bedrock_player(&server.basic_config, player, &server) => {}
        () = async {
            loop {
                packets.extend(bedrock_packets(&client).await);
                tokio::time::sleep(std::time::Duration::from_millis(1)).await;
            }
        } => {}
    }
    packets.extend(bedrock_packets(&client).await);
    let tells = |id: i32, what: &[u8]| {
        packets.iter().any(|packet| {
            let mut payload = packet.as_ref();
            let is_packet = VarUInt::read(&mut payload).is_ok_and(|read| read.0 as i32 == id);
            is_packet && payload.windows(what.len()).any(|part| part == what)
        })
    };
    let actor = DisplayEntity::BEDROCK_IDENTIFIER.as_bytes();
    assert!(tells(CActorPropertySchema::PACKET_ID, actor));
    for actor in [actor, b"join_test:golem"] {
        assert!(tells(CAvailableActorIdentifiers::PACKET_ID, actor));
    }
    for name in [&b"join_test:ruby"[..], b"join_test:ore"] {
        assert!(tells(CItemRegistry::PACKET_ID, name));
    }
    assert!(tells(CStartGame::PACKET_ID, b"join_test:ore"));
    // Multiplayer, on the LAN and for everybody, and then whether there are commands
    assert!(tells(CStartGame::PACKET_ID, &[1, 1, 8, 8, 1, 0]));
    assert!(!tells(CStartGame::PACKET_ID, &[1, 1, 8, 8, 0, 0]));
    server.shutdown().await;
    Ok(())
}

fn force_test_chunk(world: &super::World) {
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
async fn breeze_wind_charge_bursts_only_above_the_flight_limit()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::entity::r#type::from_type;
    use crate::test_support;
    use puffkin_data::{dimension::Dimension, entity::EntityType};
    use puffkin_util::math::vector3::Vector3;

    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let limit = Vector3::new(8.5, f64::from(world.get_top_y() + 30), 8.5);
    let spawn = || {
        from_type(
            &EntityType::BREEZE_WIND_CHARGE,
            limit,
            &world,
            Uuid::new_v4(),
        )
    };
    let unloaded = spawn();
    unloaded.tick(unloaded.as_ref(), &server);
    assert!(unloaded.get_entity().is_removed());

    force_test_chunk(&world);
    let charge = spawn();
    charge
        .get_entity()
        .set_velocity(Vector3::new(0.0, 1.0, 0.0));
    charge.tick(charge.as_ref(), &server);
    assert!(!charge.get_entity().is_removed());

    // A second move would put the cow outside the burst radius.
    charge
        .get_entity()
        .set_velocity(Vector3::new(0.0, 8.0, 0.0));
    let target = from_type(
        &EntityType::COW,
        limit.add_raw(2.0, 1.0, 0.0),
        &world,
        Uuid::new_v4(),
    );
    world.add_entity_silent(target.clone());
    charge.tick(charge.as_ref(), &server);
    assert!(charge.get_entity().is_removed());
    assert!(target.get_entity().velocity.load().x > 0.0);
    server.stop();
    server.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn passenger_of_a_player_ticks_once_with_or_without_a_root_vehicle()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::entity::{EntityBase, r#type::from_type};
    use crate::test_support;
    use puffkin_data::{dimension::Dimension, entity::EntityType};
    use puffkin_util::math::vector3::Vector3;
    use std::{sync::Arc, sync::atomic::Ordering::Relaxed};

    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    force_test_chunk(&world);
    let position = Vector3::new(8.5, 194.0, 8.5);
    let (player, _peer) = test_support::java_sound_recipient(&server, &world, "Notch")?;
    player.get_entity().set_pos(position);
    let player_vehicle: Arc<dyn EntityBase> = player.clone();
    let passenger = from_type(&EntityType::MARKER, position, &world, Uuid::new_v4());
    assert!(world.spawn_entity(passenger.clone()));
    assert!(
        player
            .get_entity()
            .add_passenger(player_vehicle.clone(), passenger.clone())
    );

    server.tick();
    assert_eq!(passenger.get_entity().tick_count.load(Relaxed), 1);

    let boat = from_type(&EntityType::OAK_BOAT, position, &world, Uuid::new_v4());
    assert!(world.spawn_entity(boat.clone()));
    assert!(
        boat.get_entity()
            .add_passenger(boat.clone(), player_vehicle)
    );
    server.tick();
    assert_eq!(passenger.get_entity().tick_count.load(Relaxed), 2);

    server.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn a_changed_block_reroutes_a_mob_on_its_way() -> Result<(), Box<dyn std::error::Error>> {
    use crate::entity::{
        Entity,
        ai::pathfinder::{Navigator, node::Node, path::Path},
        mob::MobEntity,
    };
    use crate::test_support::{self, ProbeMob};
    use puffkin_data::{Block, entity::EntityType};
    use puffkin_util::math::vector3::Vector3;
    use puffkin_world::world::BlockFlags;
    use std::sync::PoisonError;

    let folder = tempfile::tempdir()?;
    let world = test_support::world(&folder);
    force_test_chunk(&world);
    world.update_active_chunks();
    world
        .level_time
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .world_age = 21;
    let blocked = BlockPos::new(4, 64, 0);
    // A mob that is busy with its route hears of the change once it is done.
    for is_busy in [false, true] {
        let mob = Arc::new(ProbeMob(MobEntity::new(Entity::new(
            world.clone(),
            Vector3::new(0.5, 64.0, 0.5),
            &EntityType::BAT,
        ))));
        let lock = || {
            let navigator = mob.0.navigator.lock();
            navigator.unwrap_or_else(PoisonError::into_inner)
        };
        let target = BlockPos::new(8, 64, 0);
        let nodes = [BlockPos::new(0, 64, 0), blocked, target].map(Node::new);
        let mut route = Path::new(nodes.into(), target, true);
        route.set_next_node_index(1);
        *lock() = Navigator::flying();
        lock().move_to_path(Some(route), 1.0, &mob.0.living_entity);
        world.add_entity_silent(mob.clone());

        let busy = is_busy.then(lock);
        let state = [&Block::STONE, &Block::AIR][usize::from(is_busy)]
            .default_state
            .id;
        world.set_block_state(&blocked, state, BlockFlags::NOTIFY_ALL);
        drop(busy);
        mob.0.process_navigation_updates();
        let next = lock().get_path().map(Path::get_next_node_index);
        assert_eq!(next, Some(0), "busy: {is_busy}");
        world.remove_entity(mob.as_ref());
    }
    world.level.shutdown().await;
    Ok(())
}

fn record(uuid: Option<Uuid>, id: &str) -> NbtCompound {
    let mut nbt = NbtCompound::new();
    nbt.put_string("id", id.to_string());
    if let Some(uuid) = uuid {
        nbt.put_uuid("UUID", uuid);
    }
    nbt
}

fn ids(data: &[NbtCompound]) -> Vec<&str> {
    data.iter()
        .filter_map(|record| record.get_string("id"))
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn comparator_callback_updates_and_saves_a_second_chest_in_the_same_flush()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::block::entities::{BlockEntity, chest::ChestBlockEntity};
    use crate::plugin::api::events::{EventPriority, block::block_physics::BlockPhysicsEvent};
    use puffkin_data::{item::Item, item_stack::ItemStack};
    use puffkin_inventory::Inventory;
    use puffkin_world::{chunk::ChunkData, world::BlockFlags};

    struct FillChest {
        trigger: BlockPos,
        target: Arc<ChestBlockEntity>,
    }

    impl EventRwHandler<BlockPhysicsEvent> for FillChest {
        fn handle<'a>(
            &'a self,
            _server: &'a Arc<Server>,
            event: &'a mut BlockPhysicsEvent,
        ) -> BoxFuture<'a, ()> {
            if event.block_pos == self.trigger {
                self.target.set_stack(0, ItemStack::new(5, &Item::DIAMOND));
                event.cancelled = true;
            }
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
    let chunk_pos = Vector2::new(0, 0);
    let chunk = ChunkData::empty_sync(0, 0);
    world.level.loaded_chunks.insert(chunk_pos, chunk.clone());
    let [first, second] = [3, 10].map(|x| Arc::new(ChestBlockEntity::new(BlockPos::new(x, 64, 3))));
    let trigger = first.position.add(1, 0, 0);
    let flags = BlockFlags::UPDATE_KNOWN_SHAPE | BlockFlags::SKIP_BLOCK_ADDED_CALLBACK;
    for chest in [&first, &second] {
        world.set_block_state(&chest.position, Block::CHEST.default_state.id, flags);
        world.add_block_entity(chest.clone());
    }
    world.set_block_state(&trigger, Block::COMPARATOR.default_state.id, flags);
    server.plugin_manager.register_blocking(
        Arc::new(FillChest {
            trigger,
            target: second.clone(),
        }),
        EventPriority::Normal,
        None,
    );
    first.mark_dirty();
    world.flush_block_entities();

    assert_eq!(second.get_stack(0).item_count, 5);
    world.refresh_saved_block_entities(&chunk);
    let saved = chunk
        .pending_block_entities
        .lock()
        .unwrap()
        .get(&second.position)
        .cloned()
        .ok_or("missing saved chest")?;
    let restored = ChestBlockEntity::from_nbt(&saved, second.position);
    assert_eq!(
        (
            second.is_comparator_dirty(),
            restored.get_stack(0).item_count
        ),
        (false, 5)
    );
    server.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn comparator_callbacks_revisit_chests_and_cycles_end()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::block::entities::{BlockEntity, chest::ChestBlockEntity};
    use crate::plugin::api::events::{EventPriority, block::block_physics::BlockPhysicsEvent};
    use puffkin_inventory::Inventory;
    use puffkin_world::{chunk::ChunkData, world::BlockFlags};
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

    /// Changes the other chest when a chest's comparator updates.
    struct ChangeOtherChest {
        comparators: [BlockPos; 2],
        chests: [Arc<ChestBlockEntity>; 2],
        changes_left: AtomicUsize,
        updates: [AtomicUsize; 2],
    }

    impl EventRwHandler<BlockPhysicsEvent> for ChangeOtherChest {
        fn handle<'a>(
            &'a self,
            _server: &'a Arc<Server>,
            event: &'a mut BlockPhysicsEvent,
        ) -> BoxFuture<'a, ()> {
            if let Some(index) = self
                .comparators
                .iter()
                .position(|pos| *pos == event.block_pos)
            {
                self.updates[index].fetch_add(1, Relaxed);
                if self
                    .changes_left
                    .fetch_update(Relaxed, Relaxed, |left| left.checked_sub(1))
                    .is_ok()
                {
                    self.chests[1 - index].mark_dirty();
                }
                event.cancelled = true;
            }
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
    let chunk = ChunkData::empty_sync(0, 0);
    world
        .level
        .loaded_chunks
        .insert(Vector2::new(0, 0), chunk.clone());
    let chests = [3, 10].map(|x| Arc::new(ChestBlockEntity::new(BlockPos::new(x, 64, 3))));
    let comparators = [4, 11].map(|x| BlockPos::new(x, 64, 3));
    let flags = BlockFlags::UPDATE_KNOWN_SHAPE | BlockFlags::SKIP_BLOCK_ADDED_CALLBACK;
    for (chest, comparator) in chests.iter().zip(&comparators) {
        world.set_block_state(&chest.position, Block::CHEST.default_state.id, flags);
        world.add_block_entity(chest.clone());
        world.set_block_state(comparator, Block::COMPARATOR.default_state.id, flags);
    }
    let handler = Arc::new(ChangeOtherChest {
        comparators,
        chests: chests.clone(),
        changes_left: AtomicUsize::new(2),
        updates: [AtomicUsize::new(0), AtomicUsize::new(0)],
    });
    server
        .plugin_manager
        .register_blocking(handler.clone(), EventPriority::Normal, None);

    chests[0].mark_dirty();
    world.flush_block_entities();
    let updates = handler.updates.each_ref().map(|count| count.load(Relaxed));
    assert_eq!(updates, [2, 1], "the first chest updates again");

    handler.changes_left.store(usize::MAX, Relaxed);
    chests[0].mark_dirty();
    world.flush_block_entities();
    world.refresh_saved_block_entities(&chunk);
    assert!(
        chests.iter().all(|chest| !chest.is_dirty()),
        "a cycle still saves"
    );
    assert!(chests.iter().any(|chest| chest.is_comparator_dirty()));

    handler.changes_left.store(0, Relaxed);
    world.flush_block_entities();
    assert!(!chests.iter().any(|chest| chest.is_comparator_dirty()));
    server.shutdown().await;
    Ok(())
}

/// Vanilla `PistonMovingBlockEntity.getCollisionShape`: space is taken where the moving block is
/// drawn, not in the cell it moves to.
#[tokio::test]
async fn moving_block_takes_space_where_it_is_drawn() -> Result<(), Box<dyn std::error::Error>> {
    use crate::world::PistonBlockEntity;
    use puffkin_data::BlockDirection;
    use puffkin_util::math::{boundingbox::BoundingBox, vector3::Vector3};
    use puffkin_world::chunk::ChunkData;

    let folder = tempfile::tempdir()?;
    let world = crate::test_support::world(&folder);
    let pos = BlockPos::new(8, 64, 8);
    let chunk_pos = pos.chunk_position();
    let chunk = ChunkData::empty_sync(chunk_pos.x, chunk_pos.y);
    world.level.insert_loaded_chunk(chunk_pos, chunk);
    world
        .level
        .set_block_state(&pos, Block::MOVING_PISTON.default_state.id);
    let stone = Block::STONE.default_state;
    // Pulled down into `pos`: halfway there it spans 64.5 to 65.5.
    let moving = PistonBlockEntity::new(pos, stone, BlockDirection::Up, false, false);
    moving.current_progress.store(0.5);
    world.add_block_entity(Arc::new(moving));

    for (y, free) in [(64.1, true), (64.6, false), (65.1, false), (65.6, true)] {
        let space = BoundingBox::new(Vector3::new(8.4, y, 8.4), Vector3::new(8.6, y + 0.2, 8.6));
        assert_eq!(world.is_space_empty(space), free, "at {y}");
        assert_eq!(world.no_block_collision(space), free, "at {y}");
    }
    world.level.shutdown().await;
    Ok(())
}

/// A sticky piston with a short pulse takes its head away and pulls a block there in one tick.
/// Clients get the first change, so it must not tell them that nothing is there.
#[tokio::test]
async fn changed_block_is_sent_as_it_is_now() -> Result<(), Box<dyn std::error::Error>> {
    use puffkin_world::{chunk::ChunkData, world::BlockFlags};

    let folder = tempfile::tempdir()?;
    let world = crate::test_support::world(&folder);
    let pos = BlockPos::new(8, 64, 8);
    let chunk_pos = pos.chunk_position();
    let chunk = ChunkData::empty_sync(chunk_pos.x, chunk_pos.y);
    world.level.insert_loaded_chunk(chunk_pos, chunk);
    let moving = Block::MOVING_PISTON.default_state.id;
    let unnoticed = BlockFlags::UPDATE_KNOWN_SHAPE;

    world.set_block_state(&pos, moving, unnoticed);
    assert_eq!(world.take_unsent_change(&pos), None);
    world.set_block_state(&pos, Block::AIR.default_state.id, BlockFlags::NOTIFY_ALL);
    world.set_block_state(&pos, moving, unnoticed);
    assert_eq!(world.take_unsent_change(&pos), Some(moving));
    world.level.shutdown().await;
    Ok(())
}

/// A block that arrives early would push players aside who still ride on it.
#[tokio::test]
async fn clients_finish_their_animation_before_a_fast_block_arrives()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::world::PistonBlockEntity;
    use puffkin_data::BlockDirection;
    use puffkin_world::chunk::ChunkData;

    let folder = tempfile::tempdir()?;
    let world = crate::test_support::world(&folder);
    let pos = BlockPos::new(8, 64, 8);
    let chunk_pos = pos.chunk_position();
    let chunk = ChunkData::empty_sync(chunk_pos.x, chunk_pos.y);
    world.level.insert_loaded_chunk(chunk_pos, chunk);
    let arrive = || {
        world
            .level
            .set_block_state(&pos, Block::MOVING_PISTON.default_state.id);
        let stone = Block::STONE.default_state;
        world.add_moving_block(PistonBlockEntity::new(
            pos,
            stone,
            BlockDirection::Up,
            true,
            false,
        ));
        for _ in 0..3 {
            if let Some(moving) = world.get_block_entity(&pos) {
                moving.tick(&world);
            }
        }
        assert_eq!(world.get_block_state_id(&pos), stone.id);
    };
    let is_sent = || world.take_unsent_change(&pos).is_some();

    arrive();
    assert!(!is_sent(), "the animation takes two ticks");
    assert!(!world.show_arrived_blocks(|_, until| until <= world.get_world_age() + 1));
    assert!(world.show_arrived_blocks(|_, until| until <= world.get_world_age() + 2));
    assert!(is_sent(), "the animation is over");

    arrive();
    assert!(!world.show_arrived_blocks_near(pos.up_height(15)));
    assert!(world.show_arrived_blocks_near(pos.up_height(14)));
    assert!(is_sent(), "a piston next to it needs to know it");
    world.level.shutdown().await;
    Ok(())
}

#[test]
fn merge_entity_records_replaces_everything_in_a_live_chunk() {
    let stale = Uuid::from_u128(1);
    let fresh = Uuid::from_u128(2);
    let mut data = vec![record(Some(stale), "minecraft:piglin")];

    merge_entity_records(
        &mut data,
        true,
        vec![record(Some(fresh), "minecraft:zombie")],
    );

    assert_eq!(ids(&data), ["minecraft:zombie"]);
    assert_eq!(data[0].get_uuid("UUID"), Some(fresh));
}

#[test]
fn merge_entity_records_empties_a_live_chunk_with_no_entities_left() {
    let mut data = vec![
        record(Some(Uuid::from_u128(1)), "minecraft:piglin"),
        record(Some(Uuid::from_u128(2)), "minecraft:zombie"),
    ];

    merge_entity_records(&mut data, true, Vec::new());

    assert!(data.is_empty());
}

#[test]
fn records_of_mobs_wait_for_their_pack() {
    use puffkin_nbt::tag::NbtTag;

    let mut pig = record(Some(Uuid::from_u128(1)), "minecraft:pig");
    let riders = ["gone:rider", "minecraft:zombie"];
    let riders = riders.map(|id| NbtTag::Compound(record(None, id)));
    pig.put_list("Passengers", riders.to_vec());
    let mut records = vec![
        record(None, "gone:golem"),
        pig,
        record(None, "minecraft:unknown"),
    ];
    let mut missing = Vec::new();
    records.retain_mut(|record| !take_missing(record, &mut missing));
    assert_eq!(ids(&missing), ["gone:golem", "gone:rider"]);
    assert_eq!(ids(&records), ["minecraft:pig", "minecraft:unknown"]);
    let riders = records[0].get_list("Passengers").unwrap();
    assert_eq!(riders.len(), 1);

    // The save of the chunk, which has the pig as an entity now.
    merge_entity_records(&mut missing, true, vec![record(None, "minecraft:pig")]);
    assert_eq!(ids(&missing), ["gone:golem", "gone:rider", "minecraft:pig"]);
}

#[test]
fn merge_entity_records_keeps_unspawned_records_of_a_dormant_chunk() {
    let dormant = Uuid::from_u128(1);
    let mut data = vec![record(Some(dormant), "minecraft:piglin")];

    merge_entity_records(
        &mut data,
        false,
        vec![record(Some(Uuid::from_u128(2)), "minecraft:zombie")],
    );

    assert_eq!(ids(&data), ["minecraft:piglin", "minecraft:zombie"]);
}

#[test]
fn merge_entity_records_replaces_a_same_uuid_record_of_a_dormant_chunk() {
    let shared = Uuid::from_u128(1);
    let mut data = vec![
        record(Some(shared), "minecraft:piglin"),
        record(Some(Uuid::from_u128(2)), "minecraft:zombie"),
    ];

    merge_entity_records(
        &mut data,
        false,
        vec![record(Some(shared), "minecraft:hoglin")],
    );

    assert_eq!(ids(&data), ["minecraft:zombie", "minecraft:hoglin"]);
    assert_eq!(
        data.iter()
            .filter(|r| r.get_uuid("UUID") == Some(shared))
            .count(),
        1
    );
}

#[test]
fn merge_entity_records_never_matches_a_record_without_a_uuid() {
    let mut data = vec![record(None, "minecraft:piglin")];

    merge_entity_records(&mut data, false, vec![record(None, "minecraft:zombie")]);

    assert_eq!(ids(&data), ["minecraft:piglin", "minecraft:zombie"]);
}

#[test]
fn merge_entity_records_is_idempotent_on_a_dormant_chunk() {
    let uuid = Uuid::from_u128(1);
    let mut data = Vec::new();

    for _ in 0..3 {
        merge_entity_records(
            &mut data,
            false,
            vec![record(Some(uuid), "minecraft:piglin")],
        );
    }

    assert_eq!(ids(&data), ["minecraft:piglin"]);
}

#[test]
fn a_shapeless_block_never_stops_a_ray() {
    // The ray always starts inside a block, usually air, and that block must not
    // count as a hit or every raycast would stop where it began.
    let pos = BlockPos::new(10, 64, 10);
    let from = puffkin_util::math::vector3::Vector3::new(10.5, 64.5, 10.5);
    let to = puffkin_util::math::vector3::Vector3::new(20.5, 64.5, 10.5);

    assert!(super::World::clip_outline_shapes(Block::AIR.default_state, &pos, from, to).is_none());
    assert!(
        super::World::clip_outline_shapes(Block::STONE.default_state, &pos, from, to).is_some()
    );
}

#[test]
fn bedrock_block_breaking_rate_uses_progress_per_tick() {
    assert_eq!(bedrock_block_breaking_rate(0.0), 0);
    assert_eq!(bedrock_block_breaking_rate(1.0 / 30.0), 2_184);
    assert_eq!(bedrock_block_breaking_rate(1.0), 65_535);
}

#[test]
fn bedrock_double_chest_block_actor_identifies_pair_and_lead() {
    let position = BlockPos::new(5, 64, 7);
    let properties = ChestLikeProperties {
        facing: HorizontalFacing::North,
        r#type: ChestType::Right,
        waterlogged: false,
    };
    let actor = bedrock_chest_block_actor(properties.to_state_id(&Block::CHEST), position).unwrap();

    assert_eq!(actor.get_int("pairx"), Some(4));
    assert_eq!(actor.get_int("pairz"), Some(7));
    assert_eq!(actor.get_bool("pairlead"), Some(true));
}

#[test]
fn game_rules_registry() {
    use puffkin_data::game_rules::{GameRule, GameRuleRegistry, GameRuleValue};

    let mut registry = GameRuleRegistry::default();
    match registry.get(&GameRule::KeepInventory) {
        GameRuleValue::Bool(v) => assert!(!v),
        GameRuleValue::Int(_) => panic!("expected bool"),
    }

    match registry.get_mut(&GameRule::KeepInventory) {
        GameRuleValue::Bool(v) => *v = true,
        GameRuleValue::Int(_) => panic!("expected bool"),
    }

    match registry.get(&GameRule::KeepInventory) {
        GameRuleValue::Bool(v) => assert!(v),
        GameRuleValue::Int(_) => panic!("expected bool"),
    }

    match registry.get(&GameRule::RandomTickSpeed) {
        GameRuleValue::Int(v) => assert_eq!(*v, 3),
        GameRuleValue::Bool(_) => panic!("expected int"),
    }

    match registry.get_mut(&GameRule::RandomTickSpeed) {
        GameRuleValue::Int(v) => *v = 20,
        GameRuleValue::Bool(_) => panic!("expected int"),
    }

    match registry.get(&GameRule::RandomTickSpeed) {
        GameRuleValue::Int(v) => assert_eq!(*v, 20),
        GameRuleValue::Bool(_) => panic!("expected int"),
    }
}

#[test]
fn natural_spawn_cap_uses_fixed_eight_chunk_radius() {
    assert_eq!(
        natural_spawn_chunk_count([Vector2::new(0, 0)].into_iter()),
        289
    );
    assert_eq!(
        natural_spawn_chunk_count([Vector2::new(0, 0), Vector2::new(1, 0)].into_iter()),
        306
    );
}

#[test]
fn natural_spawn_chunk_cache_invalidates_when_players_move() {
    let mut cache = NaturalSpawnChunkCache::default();
    assert_eq!(cache.count(vec![Vector2::new(0, 0)]), 289);
    assert_eq!(
        cache.count(vec![Vector2::new(0, 0), Vector2::new(1, 0)]),
        306
    );
    assert_eq!(cache.count(vec![Vector2::new(1, 0)]), 289);
}

#[tokio::test]
async fn passive_cadence_selects_persistent_categories_by_world_age()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::world::natural_spawner::SpawnState;
    use puffkin_data::entity::MobCategory;

    let folder = tempfile::tempdir()?;
    let world = crate::test_support::world(&folder);
    let mut state = SpawnState::empty();
    state.set_spawnable_chunk_count(289);

    world
        .level_time
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .load_from(400, 1);
    let categories = spawn_list_for_tick(&world, &state, true, false);
    assert!(
        !categories
            .iter()
            .any(|category| category.id == MobCategory::CREATURE.id)
    );

    world
        .level_time
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .load_from(1, 400);
    let categories = spawn_list_for_tick(&world, &state, true, false);
    assert!(
        categories
            .iter()
            .any(|category| category.id == MobCategory::CREATURE.id)
    );

    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn stale_block_entity_snapshot_cannot_undo_a_save_or_removal()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::block::entities::{BlockEntity, chest::ChestBlockEntity};
    use puffkin_world::chunk::ChunkData;
    use std::{
        any::Any,
        sync::{Arc, Mutex, atomic::AtomicI32, atomic::Ordering::Relaxed, mpsc},
    };

    struct PausedSnapshot {
        value: AtomicI32,
        captured: mpsc::Sender<()>,
        resume: Mutex<Option<mpsc::Receiver<()>>>,
    }

    impl BlockEntity for PausedSnapshot {
        fn write_nbt(&self, nbt: &mut NbtCompound) {
            let value = self.value.load(Relaxed);
            let resume = self.resume.lock().unwrap().take();
            if let Some(resume) = resume {
                self.captured.send(()).unwrap();
                resume.recv_timeout(HANG_TIMEOUT).unwrap();
            }
            nbt.put_int("value", value);
        }

        fn from_nbt(_: &NbtCompound, _: BlockPos) -> Self {
            panic!("the snapshot fixture is never loaded")
        }

        fn resource_location(&self) -> &'static str {
            ChestBlockEntity::ID
        }

        fn get_position(&self) -> BlockPos {
            BlockPos::new(1, 64, 1)
        }

        fn as_any(&self) -> &dyn Any {
            self
        }
    }

    let folder = tempfile::tempdir()?;
    let world = crate::test_support::world(&folder);
    let chunk = ChunkData::empty_sync(0, 0);
    world
        .level
        .loaded_chunks
        .insert(Vector2::new(0, 0), chunk.clone());
    let (captured_tx, captured_rx) = mpsc::channel();
    let (resume_tx, resume_rx) = mpsc::channel();
    let entity = Arc::new(PausedSnapshot {
        value: AtomicI32::new(1),
        captured: captured_tx,
        resume: Mutex::new(Some(resume_rx)),
    });
    let entities: [Arc<dyn BlockEntity>; 1] = [entity.clone()];
    world.add_block_entity(entity.clone());
    std::thread::scope(|scope| {
        scope.spawn(|| world.write_block_entities_to_chunk(&chunk, &entities));
        captured_rx.recv_timeout(HANG_TIMEOUT).unwrap();
        entity.value.store(2, Relaxed);
        world.write_block_entities_to_chunk(&chunk, &entities);
        resume_tx.send(()).unwrap();
    });
    assert_eq!(
        chunk
            .pending_block_entities
            .lock()
            .unwrap()
            .get(&entity.get_position())
            .and_then(|nbt| nbt.get_int("value")),
        Some(2)
    );

    let (resume_tx, resume_rx) = mpsc::channel();
    *entity.resume.lock().unwrap() = Some(resume_rx);
    let pos = entity.get_position();
    std::thread::scope(|scope| {
        scope.spawn(|| world.write_block_entities_to_chunk(&chunk, &entities));
        captured_rx.recv_timeout(HANG_TIMEOUT).unwrap();
        world.remove_block_entity(&pos);
        resume_tx.send(()).unwrap();
    });
    assert!(
        !chunk
            .pending_block_entities
            .lock()
            .unwrap()
            .contains_key(&pos)
    );
    assert!(world.get_block_entity(&pos).is_none());

    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn a_chest_that_is_being_saved_keeps_its_chunk_unsaved()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::block::entities::{BlockEntity, chest::ChestBlockEntity};
    use puffkin_data::{item::Item, item_stack::ItemStack};
    use puffkin_inventory::Inventory;
    use puffkin_world::chunk::ChunkData;
    use std::{sync::Arc, time::Instant};

    let folder = tempfile::tempdir()?;
    let world = crate::test_support::world(&folder);
    let chunk = ChunkData::empty_sync(0, 0);
    let chest = Arc::new(ChestBlockEntity::new(BlockPos::new(1, 64, 1)));
    world.add_block_entity(chest.clone());
    world.sync_block_entities_to_chunk(&chunk, false);
    chunk.mark_dirty(false);
    chest.set_stack(2, ItemStack::new(7, &Item::EMERALD));

    // The save has to wait for the items, after it cleared the chest's own flag.
    let items = chest.items.write().unwrap();
    std::thread::scope(|scope| {
        scope.spawn(|| world.sync_block_entities_to_chunk(&chunk, false));
        let deadline = Instant::now() + HANG_TIMEOUT;
        while chest.is_dirty() {
            assert!(Instant::now() < deadline, "the save never started");
            std::thread::yield_now();
        }
        let unsaved = chunk.is_dirty();
        drop(items);
        assert!(unsaved, "an unload would drop the chest without saving it");
    });

    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn block_entity_save_refreshes_hopper_and_spawner_countdowns()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::block::entities::{hopper::HopperBlockEntity, mob_spawner::MobSpawnerBlockEntity};
    use puffkin_world::chunk::ChunkData;
    use std::{sync::Arc, sync::atomic::Ordering::Relaxed};

    let folder = tempfile::tempdir()?;
    let world = crate::test_support::world(&folder);
    let chunk = ChunkData::empty_sync(0, 0);
    world
        .level
        .loaded_chunks
        .insert(Vector2::new(0, 0), chunk.clone());

    let hopper_pos = BlockPos::new(1, 64, 1);
    let hopper = Arc::new(HopperBlockEntity::new(hopper_pos));
    hopper.cooldown_time.store(8, Relaxed);
    world.add_block_entity(hopper.clone());

    let spawner_pos = BlockPos::new(2, 64, 1);
    let spawner = Arc::new(MobSpawnerBlockEntity::new(spawner_pos, None));
    spawner.delay.store(200, Relaxed);
    world.add_block_entity(spawner.clone());

    world.sync_block_entities_to_chunk(&chunk, false);
    chunk.mark_dirty(false);
    world.sync_block_entities_to_chunk(&chunk, false);
    assert!(!chunk.is_dirty(), "unchanged countdowns should stay clean");

    hopper.cooldown_time.store(7, Relaxed);
    world.sync_block_entities_to_chunk(&chunk, false);
    assert_eq!(
        chunk
            .pending_block_entities
            .lock()
            .unwrap()
            .get(&hopper_pos)
            .and_then(|nbt| nbt.get_int("TransferCooldown")),
        Some(7)
    );
    chunk.mark_dirty(false);

    spawner.delay.store(100, Relaxed);
    world.sync_block_entities_to_chunk(&chunk, true);
    assert_eq!(
        chunk
            .pending_block_entities
            .lock()
            .unwrap()
            .get(&spawner_pos)
            .and_then(|nbt| nbt.get_short("Delay")),
        Some(100)
    );

    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn block_entity_save_refreshes_moving_block_progress()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::block::entities::piston::PistonBlockEntity;
    use puffkin_data::{Block, BlockDirection};
    use puffkin_world::chunk::ChunkData;
    use std::sync::Arc;

    let folder = tempfile::tempdir()?;
    let world = crate::test_support::world(&folder);
    let chunk = ChunkData::empty_sync(0, 0);
    world
        .level
        .loaded_chunks
        .insert(Vector2::new(0, 0), chunk.clone());

    let pos = BlockPos::new(1, 64, 1);
    let moving = Arc::new(PistonBlockEntity::new(
        pos,
        Block::STONE.default_state,
        BlockDirection::Up,
        true,
        false,
    ));
    world.add_block_entity(moving.clone());

    world.sync_block_entities_to_chunk(&chunk, false);
    chunk.mark_dirty(false);
    world.sync_block_entities_to_chunk(&chunk, false);
    assert!(!chunk.is_dirty(), "unchanged progress should stay clean");

    moving.last_progress.store(0.5);
    world.sync_block_entities_to_chunk(&chunk, true);
    assert_eq!(
        chunk
            .pending_block_entities
            .lock()
            .unwrap()
            .get(&pos)
            .and_then(|nbt| nbt.get_float("progress")),
        Some(0.5)
    );

    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn block_entity_save_refreshes_changed_timers_and_custom_data()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::block::entities::{
        BlockEntity, furnace::FurnaceBlockEntity,
        furnace_like_block_entity::CookingBlockEntityBase, jukebox::JukeboxBlockEntity,
    };
    use puffkin_data::{
        Block, block_properties::JukeboxLikeProperties, item::Item, item_stack::ItemStack,
    };
    use puffkin_inventory::Inventory;
    use puffkin_nbt::tag::NbtTag;
    use puffkin_world::chunk::ChunkData;
    use std::sync::Arc;

    let folder = tempfile::tempdir()?;
    let world = crate::test_support::world(&folder);
    let chunk_pos = Vector2::new(0, 0);
    let chunk = ChunkData::empty_sync(chunk_pos.x, chunk_pos.y);
    world.level.loaded_chunks.insert(chunk_pos, chunk.clone());

    let furnace_pos = BlockPos::new(1, 64, 1);
    let furnace = Arc::new(FurnaceBlockEntity::new(furnace_pos));
    furnace.set_stack(0, ItemStack::new(1, &Item::RAW_IRON));
    furnace.set_lit_time_remaining(30);
    world.add_block_entity(furnace.clone());

    let jukebox_pos = BlockPos::new(2, 64, 1);
    let mut playing = NbtCompound::new();
    let disc = ItemStack::new(1, &Item::MUSIC_DISC_13)
        .to_nbt()
        .ok_or("missing disc NBT")?;
    playing.put("RecordItem", disc);
    playing.put_long("ticks_since_song_started", 1);
    let jukebox = Arc::new(JukeboxBlockEntity::from_nbt(&playing, jukebox_pos));
    world.add_block_entity(jukebox.clone());
    let mut jukebox_props = JukeboxLikeProperties::default(&Block::JUKEBOX);
    jukebox_props.has_record = true;
    world.write_block_state_if(
        &jukebox_pos,
        jukebox_props.to_state_id(&Block::JUKEBOX),
        |_| true,
    );

    world.sync_block_entities_to_chunk(&chunk, false);
    chunk.mark_dirty(false);
    world.sync_block_entities_to_chunk(&chunk, false);
    assert!(!chunk.is_dirty(), "unchanged entities should stay clean");

    let saved = |pos: BlockPos| {
        chunk
            .pending_block_entities
            .lock()
            .unwrap()
            .get(&pos)
            .cloned()
            .ok_or("missing saved block entity")
    };

    furnace.tick(&world);
    world.sync_block_entities_to_chunk(&chunk, false);
    assert_eq!(saved(furnace_pos)?.get_int("lit_time_remaining"), Some(29));
    assert_eq!(saved(furnace_pos)?.get_int("cooking_time_spent"), Some(1));
    chunk.mark_dirty(false);

    jukebox.tick(&world);
    world.sync_block_entities_to_chunk(&chunk, false);
    assert_eq!(
        saved(jukebox_pos)?.get_long("ticks_since_song_started"),
        Some(2)
    );
    chunk.mark_dirty(false);

    world.set_block_entity_custom_data(&furnace_pos, "test", "value", NbtTag::Int(42));
    world.sync_block_entities_to_chunk(&chunk, false);
    assert_eq!(
        saved(furnace_pos)?
            .get_compound("PuffkinCustomData")
            .and_then(|data| data.get_compound("test"))
            .and_then(|data| data.get_int("value")),
        Some(42)
    );
    chunk.mark_dirty(false);

    world.remove_block_entity_custom_data(&furnace_pos, "test", "value");
    world.sync_block_entities_to_chunk(&chunk, true);
    assert!(
        saved(furnace_pos)?
            .get_compound("PuffkinCustomData")
            .is_none()
    );

    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn chest_items_survive_chunk_unload_after_clean_save()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::block::entities::{BlockEntity, chest::ChestBlockEntity};
    use puffkin_data::{item::Item, item_stack::ItemStack};
    use puffkin_inventory::Inventory;
    use std::sync::{Arc, atomic::Ordering};

    let folder = tempfile::tempdir()?;
    let server = crate::test_support::server(&folder).await?;
    let world = server
        .worlds
        .load()
        .first()
        .cloned()
        .ok_or("missing overworld")?;
    let chunk_pos = Vector2::new(0, 0);
    let chest_pos = BlockPos::new(2, 64, 3);

    set_test_ticket(&world, chunk_pos, true);
    world.level.get_or_fetch_chunk(chunk_pos, |_| ()).await;

    let chest = Arc::new(ChestBlockEntity::new(chest_pos));
    world.add_block_entity(chest.clone());

    // Persist the initial empty chest so `chunk.is_dirty()` becomes false.
    world.save().await?;
    wait_until(HANG_TIMEOUT, || {
        world
            .level
            .read_chunk_sync(&chunk_pos, |chunk| !chunk.is_dirty())
            .unwrap_or(false)
    })
    .await?;

    // Modify chest inventory without changing any block state.
    chest.set_stack(0, ItemStack::new(12, &Item::DIAMOND));
    assert!(chest.is_dirty());

    // Drop the ticket and let the chunk scheduler unload the chunk directly.
    set_test_ticket(&world, chunk_pos, false);
    world.level.should_unload.store(true, Ordering::Relaxed);
    world.level.level_channel.notify();
    wait_until(HANG_TIMEOUT, || {
        !world.level.is_chunk_loaded(&chunk_pos) && !world.block_entities.contains_key(&chunk_pos)
    })
    .await?;
    server.shutdown().await;

    let reopened = crate::test_support::server(&folder).await?;
    let world2 = reopened
        .worlds
        .load()
        .first()
        .cloned()
        .ok_or("missing reopened overworld")?;
    world2.level.get_or_fetch_chunk(chunk_pos, |_| ()).await;
    let loaded_chest = world2
        .get_block_entity(&chest_pos)
        .and_then(BlockEntity::get_inventory)
        .ok_or("missing reopened chest block entity")?;
    let stack = loaded_chest.get_stack(0);
    assert_eq!(stack.item.id, Item::DIAMOND.id);
    assert_eq!(stack.item_count, 12);

    reopened.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn dragon_fight_periodic_autosave() -> Result<(), Box<dyn std::error::Error>> {
    use super::dragon_fight::SAVE_FILE;
    use crate::test_support::world_in_dimension;
    use puffkin_data::dimension::Dimension;
    use puffkin_world::world_info::data_files::{minecraft_data_dir, read_saved_data};

    let folder = tempfile::tempdir()?;
    let world = world_in_dimension(&folder, Dimension::THE_END);
    world
        .dragon_fight
        .as_ref()
        .ok_or("missing fight")?
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .previously_killed = true;
    world
        .level_time
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .world_age = world.level.autosave_ticks as i64 - 1;
    world.tick_environment();

    let end = &world.level.level_folder.dim_folder;
    let path = minecraft_data_dir(end).join(SAVE_FILE);
    wait_until(HANG_TIMEOUT, || path.exists()).await?;
    let saved = read_saved_data(end, SAVE_FILE)?.ok_or("missing fight save")?;
    assert_eq!(saved.get_bool("previously_killed"), Some(true));
    Ok(())
}

#[tokio::test]
async fn world_border_survives_a_reload_after_autosave() -> Result<(), Box<dyn std::error::Error>> {
    use crate::test_support::world_in_dimension;
    use puffkin_data::dimension::Dimension;
    use puffkin_world::world_info::data_files::minecraft_data_dir;

    let folder = tempfile::tempdir()?;
    let world = world_in_dimension(&folder, Dimension::THE_NETHER);
    let saved = {
        let mut border = world
            .worldborder
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        border.set_center(&world, 100.5, -200.25);
        border.set_diameter(&world, 500.0, None);
        border.set_diameter(&world, 250.0, Some(100));
        border.set_damage_per_block(1.5);
        border.set_damage_buffer(2.0);
        border.set_warning_delay(&world, 400);
        border.set_warning_distance(&world, 12);
        border.to_data()
    };
    world
        .level_time
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .world_age = world.level.autosave_ticks as i64 - 1;
    world.tick_environment();

    let path = minecraft_data_dir(&world.level.level_folder.dim_folder).join("world_border.dat");
    wait_until(HANG_TIMEOUT, || path.exists()).await?;
    world.level.shutdown().await;

    let reloaded = world_in_dimension(&folder, Dimension::THE_NETHER);
    let border = reloaded
        .worldborder
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .to_data();
    assert_eq!((border.size, border.lerp_time), (497.5, 99));
    assert_eq!(
        border,
        puffkin_world::world_info::data_files::WorldBorderData {
            size: 497.5,
            lerp_time: 99,
            ..saved
        }
    );
    Ok(())
}

#[tokio::test]
async fn custom_data_is_saved_for_each_dimension() -> Result<(), Box<dyn std::error::Error>> {
    use crate::test_support::world_in_dimension;
    use puffkin_data::dimension::Dimension;
    use puffkin_nbt::tag::NbtTag;

    let folder = tempfile::tempdir()?;
    for (dimension, value) in [(Dimension::OVERWORLD, 1), (Dimension::THE_NETHER, 2)] {
        let world = world_in_dimension(&folder, dimension);
        assert_eq!(world.get_custom_data("plugin", "value"), None);
        world.set_custom_data("plugin", "value", NbtTag::Int(value));
        world.save().await?;
        world.level.shutdown().await;
    }

    let world = world_in_dimension(&folder, Dimension::OVERWORLD);
    assert_eq!(
        world.get_custom_data("plugin", "value"),
        Some(NbtTag::Int(1))
    );
    world.remove_custom_data("plugin", "value");
    world.save().await?;
    world.level.shutdown().await;

    let world = world_in_dimension(&folder, Dimension::OVERWORLD);
    assert_eq!(world.get_custom_data("plugin", "value"), None);
    Ok(())
}

#[tokio::test]
async fn chest_items_persist_on_autosave_when_only_chest_modified()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::block::entities::{BlockEntity, chest::ChestBlockEntity};
    use puffkin_data::{item::Item, item_stack::ItemStack};
    use puffkin_inventory::Inventory;
    use std::sync::{Arc, atomic::Ordering};

    let folder = tempfile::tempdir()?;
    let server = crate::test_support::server(&folder).await?;
    let world = server
        .worlds
        .load()
        .first()
        .cloned()
        .ok_or("missing overworld")?;
    let chunk_pos = Vector2::new(0, 0);
    let chest_pos = BlockPos::new(1, 64, 1);

    set_test_ticket(&world, chunk_pos, true);
    world.level.get_or_fetch_chunk(chunk_pos, |_| ()).await;

    let chest = Arc::new(ChestBlockEntity::new(chest_pos));
    world.add_block_entity(chest.clone());
    world.save().await?;
    wait_until(HANG_TIMEOUT, || {
        world
            .level
            .read_chunk_sync(&chunk_pos, |chunk| !chunk.is_dirty())
            .unwrap_or(false)
    })
    .await?;

    chest.set_stack(2, ItemStack::new(7, &Item::EMERALD));
    assert!(chest.is_dirty());

    // Trigger the periodic autosave flag without calling `World::save()`.
    world.level.should_save.store(true, Ordering::Relaxed);
    world.level.level_channel.notify();
    wait_until(HANG_TIMEOUT, || {
        !chest.is_dirty()
            && world
                .level
                .read_chunk_sync(&chunk_pos, |chunk| !chunk.is_dirty())
                .unwrap_or(false)
    })
    .await?;

    // Detach the save hook so shutdown cannot mask a failed autosave.
    world.level.chunk_save_hook.store(Arc::new(None));
    world.block_entities.clear();
    world.ticking_block_entities.clear();
    server.shutdown().await;

    let reopened = crate::test_support::server(&folder).await?;
    let world2 = reopened
        .worlds
        .load()
        .first()
        .cloned()
        .ok_or("missing reopened overworld")?;
    world2.level.get_or_fetch_chunk(chunk_pos, |_| ()).await;
    let loaded_chest = world2
        .get_block_entity(&chest_pos)
        .and_then(BlockEntity::get_inventory)
        .ok_or("missing autosaved chest block entity")?;
    let stack = loaded_chest.get_stack(2);
    assert_eq!(stack.item.id, Item::EMERALD.id);
    assert_eq!(stack.item_count, 7);

    reopened.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn player_disconnect_releases_tickets_and_persists_chest_on_unload()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::block::entities::chest::ChestBlockEntity;
    use puffkin_data::{item::Item, item_stack::ItemStack};
    use puffkin_inventory::Inventory;
    use std::sync::{Arc, atomic::Ordering};

    let folder = tempfile::tempdir()?;
    let server = crate::test_support::server(&folder).await?;
    let world = server
        .worlds
        .load()
        .first()
        .cloned()
        .ok_or("missing overworld")?;
    let (player, _peer) =
        crate::test_support::java_sound_recipient(&server, &world, "chest_tester")?;

    let chunk_pos = Vector2::new(0, 0);
    let chest_pos = BlockPos::new(0, 64, 0);
    super::chunker::update_position(&player);
    wait_until(HANG_TIMEOUT, || world.level.is_chunk_watched(&chunk_pos)).await?;
    world.level.get_or_fetch_chunk(chunk_pos, |_| ()).await;

    let chest = Arc::new(ChestBlockEntity::new(chest_pos));
    world.add_block_entity(chest.clone());
    world.save().await?;
    wait_until(HANG_TIMEOUT, || {
        world
            .level
            .read_chunk_sync(&chunk_pos, |chunk| !chunk.is_dirty())
            .unwrap_or(false)
    })
    .await?;

    chest.set_stack(4, ItemStack::new(5, &Item::NETHERITE_INGOT));

    player.remove().await;
    assert!(!world.level.is_chunk_retained(&chunk_pos));

    world.level.should_unload.store(true, Ordering::Relaxed);
    world.level.level_channel.notify();
    wait_until(HANG_TIMEOUT, || {
        !world.level.is_chunk_loaded(&chunk_pos) && !world.block_entities.contains_key(&chunk_pos)
    })
    .await?;

    world.level.get_or_fetch_chunk(chunk_pos, |_| ()).await;
    let loaded_chest = world
        .get_block_entity(&chest_pos)
        .and_then(crate::block::entities::BlockEntity::get_inventory)
        .ok_or("missing chest after disconnect unload")?;
    let stack = loaded_chest.get_stack(4);
    assert_eq!(stack.item.id, Item::NETHERITE_INGOT.id);
    assert_eq!(stack.item_count, 5);

    for w in server.worlds.load().iter() {
        w.shutdown().await?;
    }
    Ok(())
}

/// Vanilla `LevelChunk.isTicking`: block entities outside the world border do not tick.
#[tokio::test]
async fn block_entities_rest_outside_the_world_border() -> Result<(), Box<dyn std::error::Error>> {
    use crate::block::entities::hopper::HopperBlockEntity;
    use puffkin_world::chunk::ChunkData;
    use rustc_hash::FxHashSet;

    let folder = tempfile::tempdir()?;
    let world = crate::test_support::world(&folder);
    let chunk_pos = Vector2::new(0, 0);
    world
        .level
        .insert_loaded_chunk(chunk_pos, ChunkData::empty_sync(0, 0));
    let inside = BlockPos::new(1, 64, 1);
    for pos in [inside, BlockPos::new(8, 64, 1)] {
        world.add_block_entity(Arc::new(HopperBlockEntity::new(pos)));
    }
    world
        .worldborder
        .lock()
        .map_err(|error| error.to_string())?
        .set_diameter(&world, 16.0, None);

    let ticking: Vec<_> = world
        .block_entities_to_tick(&FxHashSet::from_iter([chunk_pos]))
        .iter()
        .map(|entity| entity.get_position())
        .collect();
    assert_eq!(ticking, [inside]);
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn blocks_are_found_in_every_section_an_area_touches()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::world::BlockFlags;
    use puffkin_data::Block;
    use puffkin_world::chunk::ChunkData;

    let folder = tempfile::tempdir()?;
    let world = crate::test_support::world(&folder);
    for (x, z) in [(-1, -1), (0, 0)] {
        world
            .level
            .insert_loaded_chunk(Vector2::new(x, z), ChunkData::empty_sync(x, z));
    }
    // In the lowest section of its chunk.
    let egg = BlockPos::new(-16, -64, -1);
    let flags = BlockFlags::SKIP_BLOCK_ADDED_CALLBACK | BlockFlags::UPDATE_KNOWN_SHAPE;
    world.set_block_state(&egg, Block::TURTLE_EGG.default_state.id, flags);
    let finds = |min: (i32, i32, i32), max: (i32, i32, i32)| {
        let [min, max] = [min, max].map(|(x, y, z)| BlockPos::new(x, y, z));
        world.is_in_sections(&Block::TURTLE_EGG, min, max)
    };
    assert!(finds((-1, -49, -16), (20, 0, 20)));
    assert!(finds((-16, -100, -1), (-16, -64, -1)));
    assert!(!finds((-1, -48, -16), (20, 0, 20)), "the section above");
    assert!(!finds((-1, -100, -16), (20, -65, 20)), "below the world");
    assert!(!finds((0, -64, 0), (40, -49, 40)), "another chunk");
    world.level.shutdown().await;
    Ok(())
}
