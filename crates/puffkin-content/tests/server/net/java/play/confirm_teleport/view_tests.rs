use arc_swap::ArcSwap;
use puffkin_config::{AdvancedConfiguration, BasicConfiguration};
use puffkin_core::data::VanillaData;
use puffkin_core::entity::EntityBase;
use puffkin_core::entity::player::Player;
use puffkin_core::net::java::JavaClient;
use puffkin_core::net::java::pending::PendingConnection;
use puffkin_core::net::{ClientPlatform, GameProfile, PacketRateLimiter, PlayerConfig};
use puffkin_core::plugin::api::events::EventPriority;
use puffkin_core::plugin::api::events::entity::entity_portal::EntityPortalEvent;
use puffkin_core::plugin::api::events::player::player_change_world::PlayerChangeWorldEvent;
use puffkin_core::plugin::api::events::player::player_leave::PlayerLeaveEvent;
use puffkin_core::plugin::server::packet::PacketSentEvent;
use puffkin_core::plugin::{BoxFuture, EventRwHandler, Payload};
use puffkin_core::server::Server;
use puffkin_core::world::World;
use puffkin_data::Block;
use puffkin_data::dimension::Dimension;
use puffkin_data::game_rules::{GameRule, GameRuleValue};
use puffkin_data::packet::CURRENT_MC_VERSION;
use puffkin_protocol::ConnectionState;
use puffkin_protocol::codec::var_int::VarInt;
use puffkin_protocol::java::client::play::{CGameEvent, CKeepAlive, CRespawn, GameEvent};
use puffkin_protocol::java::packet_decoder::TCPNetworkDecoder;
use puffkin_protocol::java::server::play::SClientCommand;
use puffkin_protocol::packet::MultiVersionJavaPacket;
use puffkin_protocol::ser::NetworkReadExt;
use puffkin_util::GameMode;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector2::Vector2;
use puffkin_util::math::vector3::Vector3;
use puffkin_world::chunk::ChunkData;
use puffkin_world::world::BlockFlags;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use uuid::Uuid;

type TestResult<T> = Result<T, Box<dyn std::error::Error>>;

type Peer = tokio::io::DuplexStream;

/// [`java_player_with_peer`] in the world of `dimension`.
async fn java_player_in(
    dimension: &Dimension,
) -> TestResult<(
    tempfile::TempDir,
    Arc<Server>,
    Arc<World>,
    Arc<Player>,
    Peer,
)> {
    let directory = tempfile::tempdir()?;
    let basic = BasicConfiguration {
        default_level_name: directory
            .path()
            .join("world")
            .to_string_lossy()
            .into_owned(),
        allow_nether: *dimension == Dimension::THE_NETHER,
        allow_end: *dimension == Dimension::THE_END,
        ..Default::default()
    };
    let mut advanced = AdvancedConfiguration::default();
    advanced.networking.bedrock.online_mode = false;
    let server = Server::new(
        basic,
        advanced,
        VanillaData::default(),
        vec![],
        puffkin_core::content::Content::EMPTY,
    )
    .await?;
    let world = server.get_loaded_world(dimension).ok_or("No world")?;
    let (player, peer) = join_test_player(&server, &world, "TeleportTest")?;
    Ok((directory, server, world, player, peer))
}

fn join_test_player(
    server: &Arc<Server>,
    world: &Arc<World>,
    name: &str,
) -> TestResult<(Arc<Player>, Peer)> {
    let (transport, peer) = tokio::io::duplex(1 << 20);
    let (read, write) = tokio::io::split(transport);
    let pending = PendingConnection::from_transport(
        Box::new(read),
        Box::new(write),
        "127.0.0.1:25565".parse()?,
        0,
        PacketRateLimiter::new(false, 0.0, 0.0),
        Arc::downgrade(server),
    );
    let profile = GameProfile {
        id: Uuid::new_v4(),
        name: name.into(),
        properties: ArcSwap::from_pointee(vec![]),
        profile_actions: None,
    };
    let mut client = JavaClient::from_pending(pending, profile.clone(), PlayerConfig::default());
    client.connection_state.store(ConnectionState::Play);
    client.start_outgoing_packet_task();
    let player = Arc::new(Player::new(
        Arc::new(ClientPlatform::Java(client)),
        profile,
        PlayerConfig::default(),
        world,
        GameMode::Creative,
    ));
    if let ClientPlatform::Java(client) = player.client.as_ref() {
        client.set_player(player.clone());
    }
    world.add_player(&player)?;
    Ok((player, peer))
}

type Decoder = TCPNetworkDecoder<tokio::io::BufReader<Peer>>;

/// The id and payload of every packet the client gets until the keep-alive marker
/// sent after them.
async fn received_packets(
    player: &Player,
    decoder: &mut Decoder,
) -> TestResult<Vec<(i32, Vec<u8>)>> {
    const MARKER: i64 = 0x7e1e_9047;
    let ClientPlatform::Java(java) = player.client.as_ref() else {
        return Err("not a Java client".into());
    };
    java.try_send_packet(&CKeepAlive::new(MARKER));
    let keep_alive_id = CKeepAlive::to_id(CURRENT_MC_VERSION);
    let mut packets = Vec::new();
    loop {
        let packet =
            tokio::time::timeout(Duration::from_secs(10), decoder.get_raw_packet()).await??;
        if packet.id == keep_alive_id && packet.payload.as_ref().get_i64_be()? == MARKER {
            return Ok(packets);
        }
        packets.push((packet.id, packet.payload.to_vec()));
    }
}

/// The id and payload of every packet the client gets up to the first with `id`.
async fn packets_through(decoder: &mut Decoder, id: i32) -> TestResult<Vec<(i32, Vec<u8>)>> {
    let mut packets = Vec::new();
    loop {
        let packet =
            tokio::time::timeout(Duration::from_secs(10), decoder.get_raw_packet()).await??;
        packets.push((packet.id, packet.payload.to_vec()));
        if packet.id == id {
            return Ok(packets);
        }
    }
}

/// Waits up to ten seconds for `done`.
async fn wait_for(mut done: impl FnMut() -> bool) -> TestResult<()> {
    for _ in 0..1000 {
        if done() {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    Err("timed out".into())
}

struct Listener<F>(F);

impl<E: Payload, F: Fn(&mut E) + Send + Sync> EventRwHandler<E> for Listener<F> {
    fn handle<'a>(&'a self, _server: &'a Arc<Server>, event: &'a mut E) -> BoxFuture<'a, ()> {
        Box::pin(async move { (self.0)(event) })
    }
}

fn listen<E: Payload + Send + Sync + 'static>(
    server: &Server,
    handler: impl Fn(&mut E) + Send + Sync + 'static,
) {
    server.plugin_manager.register_blocking(
        Arc::new(Listener(handler)),
        EventPriority::Normal,
        None,
    );
}

fn in_list(players: &[Arc<Player>], player: &Player) -> bool {
    players
        .iter()
        .any(|p| p.gameprofile.id == player.gameprofile.id)
}

const PORTAL: BlockPos = BlockPos::new(0, 63, 0);

/// The player steps into the End's exit portal on two ticks.
fn enter_exit_portal(server: &Server, player: &Arc<Player>) {
    enter_portal_in_the_end(server, player, &Block::END_PORTAL);
}

fn enter_portal_in_the_end(server: &Server, player: &Arc<Player>, portal: &Block) {
    let end = player.world();
    end.level
        .loaded_chunks
        .insert(Vector2::new(0, 0), ChunkData::empty_sync(0, 0));
    end.set_block_state(&PORTAL, portal.default_state.id, BlockFlags::empty());
    let overworld = server.get_world_from_dimension(&Dimension::OVERWORLD);
    // Keep the spawn search inside the preloaded test chunk.
    overworld.set_game_rule(&GameRule::RespawnRadius, GameRuleValue::Int(0));
    let spawn = overworld.get_spawn_location().0.chunk_position();
    overworld
        .level
        .loaded_chunks
        .insert(spawn, ChunkData::empty_sync(spawn.x, spawn.y));
    for _ in 0..2 {
        player.get_entity().try_use_portal(
            player.as_ref(),
            overworld.clone(),
            PORTAL,
            if portal == &Block::END_PORTAL {
                puffkin_core::world::portal::PortalType::End
            } else {
                puffkin_core::world::portal::PortalType::Nether
            },
        );
    }
}

#[tokio::test]
async fn end_portal_return_uses_a_safe_bed_exit_and_faces_the_bed() -> TestResult<()> {
    let (_dir, server, end, player, _peer) = java_player_in(&Dimension::THE_END).await?;
    let world = server.find_respawn_dimension();
    let bed = BlockPos::new(8, 64, 8);
    world
        .level
        .loaded_chunks
        .insert(bed.chunk_position(), ChunkData::empty_sync(0, 0));
    world.set_block_state(
        &bed.down(),
        Block::STONE.default_state.id,
        BlockFlags::empty(),
    );
    world.set_block_state(
        &bed.add(1, -1, 0),
        Block::STONE.default_state.id,
        BlockFlags::empty(),
    );
    world.set_block_state(&bed, Block::RED_BED.default_state.id, BlockFlags::empty());
    player.set_respawn_point(&world, bed, 0.0, 0.0, false);
    let exit =
        puffkin_core::world::portal::PortalType::end_destination(&end, world, player.as_ref())
            .await
            .ok_or("missing return destination")?;
    assert_eq!(exit.position, Vector3::new(9.5, 64.0, 8.5));
    // Vanilla's rounding of a quarter turn
    assert_eq!(exit.yaw, Some(89.999_99));
    assert!(!exit.missing_respawn_block);
    Ok(())
}

#[tokio::test]
async fn end_portal_return_preserves_anchor_charge_until_death() -> TestResult<()> {
    use puffkin_data::block_properties::RespawnAnchorLikeProperties as Anchor;
    let (_dir, _server, world, player, _peer) = java_player_in(&Dimension::THE_NETHER).await?;
    let anchor = BlockPos::new(8, 64, 8);
    world
        .level
        .loaded_chunks
        .insert(anchor.chunk_position(), ChunkData::empty_sync(0, 0));
    world.set_block_state(
        &anchor.add(0, -1, -1),
        Block::STONE.default_state.id,
        BlockFlags::empty(),
    );
    world.set_block_state(
        &anchor,
        Anchor { charges: 1 }.to_state_id(&Block::RESPAWN_ANCHOR),
        BlockFlags::empty(),
    );
    player.set_respawn_point(&world, anchor, 45.0, 0.0, false);
    for consume in [false, true] {
        let exit = player
            .calculate_respawn_point(consume)
            .await
            .ok_or("missing anchor exit")?;
        assert_eq!(exit.position, Vector3::new(8.5, 64.0, 7.5));
        assert_eq!(exit.yaw, -4.941_56e-6);
        let state = Anchor::from_state_id(world.get_block_state_id(&anchor));
        assert_eq!(state.charges, u8::from(!consume));
    }
    Ok(())
}

fn perform_respawn(player: &Arc<Player>) -> TestResult<()> {
    let ClientPlatform::Java(java) = player.client.as_ref() else {
        return Err("not a Java client".into());
    };
    java.handle_client_status(
        player,
        &SClientCommand {
            action_id: VarInt(SClientCommand::PERFORM_RESPAWN),
        },
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn the_first_end_exit_rolls_the_credits_out_of_the_level_until_they_end() -> TestResult<()> {
    let (_directory, server, end, player, peer) = java_player_in(&Dimension::THE_END).await?;
    let overworld = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let mut decoder = TCPNetworkDecoder::new(tokio::io::BufReader::new(peer));
    let portal_events = Arc::new(AtomicUsize::new(0));
    listen(&server, {
        let portal_events = portal_events.clone();
        move |event: &mut EntityPortalEvent| {
            assert_eq!(event.portal_pos, PORTAL);
            portal_events.fetch_add(1, Ordering::Relaxed);
        }
    });
    let win_game = |packets: &[(i32, Vec<u8>)]| {
        packets
            .iter()
            .filter(|(id, payload)| {
                *id == CGameEvent::to_id(CURRENT_MC_VERSION)
                    && payload.first() == Some(&(GameEvent::WinGame as u8))
            })
            .count()
    };
    let respawns = |packets: &[(i32, Vec<u8>)]| {
        packets
            .iter()
            .filter(|(id, _)| *id == CRespawn::to_id(CURRENT_MC_VERSION))
            .count()
    };

    // Stepping into the portal fires the event and rolls the credits, once.
    player
        .get_entity()
        .velocity
        .store(Vector3::new(0.5, -1.0, 0.0));
    enter_exit_portal(&server, &player);
    assert_eq!(portal_events.load(Ordering::Relaxed), 1);
    assert!(player.won_game.load(Ordering::Relaxed));
    assert!(player.seen_credits.load(Ordering::Relaxed));
    assert!(player.get_entity().portal_manager.lock().unwrap().is_none());
    // Out of the level, but still online.
    assert!(!in_list(&end.players.load(), &player));
    assert!(in_list(&end.players_in_credits.load(), &player));
    assert!(server.get_player_by_uuid(player.gameprofile.id).is_some());
    assert!(in_list(&server.get_all_players(), &player));
    server.broadcast_server_links(&[]);
    let packets = received_packets(&player, &mut decoder).await?;
    assert!(packets.iter().any(|(id, _)| *id
        == puffkin_protocol::java::client::play::CPlayServerLinks::to_id(CURRENT_MC_VERSION)));
    assert_eq!(win_game(&packets), 1);
    assert_eq!(respawns(&packets), 0);

    // The client closes the credits.
    perform_respawn(&player)?;
    let mut packets = packets_through(&mut decoder, CRespawn::to_id(CURRENT_MC_VERSION)).await?;
    assert!(Arc::ptr_eq(&player.world(), &overworld));
    assert_eq!(player.get_entity().velocity.load(), Vector3::default());
    assert!(end.players_in_credits.load().is_empty());
    assert!(!player.won_game.load(Ordering::Relaxed));
    packets.extend(received_packets(&player, &mut decoder).await?);
    assert_eq!(win_game(&packets), 0);
    assert_eq!(respawns(&packets), 1);
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_nether_portal_in_the_end_rolls_no_credits() -> TestResult<()> {
    let (_directory, server, _end, player, _peer) = java_player_in(&Dimension::THE_END).await?;

    enter_portal_in_the_end(&server, &player, &Block::NETHER_PORTAL);
    assert!(!player.won_game.load(Ordering::Relaxed));
    assert!(!player.seen_credits.load(Ordering::Relaxed));
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cancelled_credits_packet_exits_the_end_without_waiting_for_respawn() -> TestResult<()> {
    let (_directory, server, end, player, _peer) = java_player_in(&Dimension::THE_END).await?;
    listen(&server, |event: &mut PacketSentEvent| {
        if event.packet_id == CGameEvent::to_id(CURRENT_MC_VERSION) {
            event.cancelled = true;
        }
    });

    enter_exit_portal(&server, &player);
    let overworld = server.get_world_from_dimension(&Dimension::OVERWORLD);
    wait_for(|| in_list(&overworld.players.load(), &player)).await?;
    assert!(!player.seen_credits.load(Ordering::Relaxed));
    assert!(!player.won_game.load(Ordering::Relaxed));
    assert!(end.players_in_credits.load().is_empty());
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cancelled_entity_portal_event_rolls_no_credits() -> TestResult<()> {
    let (_directory, server, end, player, _peer) = java_player_in(&Dimension::THE_END).await?;
    listen(&server, |event: &mut EntityPortalEvent| {
        event.cancelled = true;
    });

    enter_exit_portal(&server, &player);
    assert!(!player.won_game.load(Ordering::Relaxed));
    assert!(!player.seen_credits.load(Ordering::Relaxed));
    assert!(in_list(&end.players.load(), &player));
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_player_kept_in_the_end_after_the_credits_is_back_in_the_level() -> TestResult<()> {
    let (_directory, server, end, player, _peer) = java_player_in(&Dimension::THE_END).await?;
    listen(&server, |event: &mut PlayerChangeWorldEvent| {
        event.cancelled = true;
    });

    enter_exit_portal(&server, &player);
    assert!(in_list(&end.players_in_credits.load(), &player));
    perform_respawn(&player)?;
    wait_for(|| in_list(&end.players.load(), &player)).await?;
    assert!(Arc::ptr_eq(&player.world(), &end));
    assert!(end.players_in_credits.load().is_empty());
    assert!(!player.won_game.load(Ordering::Relaxed));
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_player_leaving_during_the_credits_leaves_the_game() -> TestResult<()> {
    let (_directory, server, end, player, _peer) = java_player_in(&Dimension::THE_END).await?;
    let left = Arc::new(AtomicUsize::new(0));
    listen(&server, {
        let left = left.clone();
        move |_: &mut PlayerLeaveEvent| {
            left.fetch_add(1, Ordering::Relaxed);
        }
    });

    enter_exit_portal(&server, &player);
    assert!(end.remove_player(&player, true).await.is_some());
    assert_eq!(left.load(Ordering::Relaxed), 1);
    assert!(end.players_in_credits.load().is_empty());
    assert!(server.get_player_by_uuid(player.gameprofile.id).is_none());
    Ok(())
}
