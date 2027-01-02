//! Helpers for the unit tests of the server crates.
//!
//! `puffkin-core` includes this file as a module, because its own tests need them as well.

#![allow(clippy::expect_used)]

use std::{
    net::{Ipv4Addr, SocketAddr},
    sync::{Arc, Weak},
};

use arc_swap::ArcSwap;
use puffkin_config::{AdvancedConfiguration, BasicConfiguration, world::LevelConfig};
use puffkin_data::dimension::Dimension;
use puffkin_util::math::vector2::Vector2;
use puffkin_util::world_seed::Seed;
use puffkin_world::{level::Level, world_info::LevelData};
use rtc::ice::mdns::MulticastDnsMode;
use webrtc::peer_connection::{
    PeerConnection, PeerConnectionBuilder, PeerConnectionEventHandler, SettingEngineBuilder,
};

use puffkin_core::{
    content::Content,
    data::VanillaData,
    net::{PacketRateLimiter, java::pending::PendingConnection},
    server::Server,
    world::World,
};

/// Only ends a hung test. Starting a thread can take seconds while many tests run.
pub const HANG_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

pub async fn server(
    folder: &tempfile::TempDir,
    content: Content,
) -> Result<Arc<Server>, puffkin_world::world_info::WorldInfoError> {
    server_with(folder, content, |_| ()).await
}

/// A server with other settings, which `configure` changes.
pub async fn server_with(
    folder: &tempfile::TempDir,
    content: Content,
    configure: impl FnOnce(&mut AdvancedConfiguration),
) -> Result<Arc<Server>, puffkin_world::world_info::WorldInfoError> {
    let basic_config = BasicConfiguration {
        default_level_name: folder.path().to_string_lossy().into_owned(),
        allow_nether: false,
        allow_end: false,
        allow_chat_reports: false,
        ..Default::default()
    };
    let mut advanced_config = AdvancedConfiguration::default();
    advanced_config.networking.java.online_mode = false;
    advanced_config.networking.bedrock.enabled = false;
    advanced_config.networking.bedrock.authentication.enabled = false;
    configure(&mut advanced_config);
    Server::new(
        basic_config,
        advanced_config,
        VanillaData::default(),
        Vec::new(),
        content,
    )
    .await
}

pub fn java_sound_recipient(
    server: &Arc<Server>,
    world: &Arc<World>,
    name: &str,
) -> Result<
    (
        Arc<puffkin_core::entity::player::Player>,
        tokio::io::DuplexStream,
    ),
    Box<dyn std::error::Error>,
> {
    java_player(server, world, uuid::Uuid::new_v4(), name)
}

/// Adds a player with a certain UUID, and returns the other end of their connection as well.
pub fn java_player(
    server: &Arc<Server>,
    world: &Arc<World>,
    id: uuid::Uuid,
    name: &str,
) -> Result<
    (
        Arc<puffkin_core::entity::player::Player>,
        tokio::io::DuplexStream,
    ),
    Box<dyn std::error::Error>,
> {
    let (pending, peer) = java_connection(server)?;
    Ok((java_player_of(pending, world, id, name)?, peer))
}

/// A connection that has not done anything yet, and its other end.
pub fn java_connection(
    server: &Arc<Server>,
) -> Result<(PendingConnection, tokio::io::DuplexStream), std::net::AddrParseError> {
    let (transport, peer) = tokio::io::duplex(65536);
    let (read, write) = tokio::io::split(transport);
    let pending = PendingConnection::from_transport(
        Box::new(read),
        Box::new(write),
        "127.0.0.1:25565".parse()?,
        0,
        PacketRateLimiter::new(false, 0.0, 0.0),
        Arc::downgrade(server),
    );
    Ok((pending, peer))
}

/// Adds the player of a connection.
pub fn java_player_of(
    pending: PendingConnection,
    world: &Arc<World>,
    id: uuid::Uuid,
    name: &str,
) -> Result<Arc<puffkin_core::entity::player::Player>, Box<dyn std::error::Error>> {
    use puffkin_core::entity::player::Player;
    use puffkin_core::net::{ClientPlatform, GameProfile, PlayerConfig, java::JavaClient};
    use puffkin_protocol::ConnectionState;
    use puffkin_util::GameMode;

    let profile = GameProfile {
        id,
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
        GameMode::Survival,
    ));
    player
        .client
        .java()
        .ok_or("Expected Java client")?
        .set_player(player.clone());
    world.add_player(&player)?;
    Ok(player)
}

pub async fn read_java_packets_through_marker(
    decoder: &mut puffkin_protocol::java::packet_decoder::TCPNetworkDecoder<
        tokio::io::BufReader<tokio::io::DuplexStream>,
    >,
    version: puffkin_util::version::JavaMinecraftVersion,
    marker: i64,
) -> Result<Vec<puffkin_protocol::RawPacket>, Box<dyn std::error::Error>> {
    use puffkin_protocol::{
        MultiVersionJavaPacket, java::client::play::CKeepAlive, ser::NetworkReadExt,
    };

    tokio::time::timeout(HANG_TIMEOUT, async {
        let mut packets = Vec::new();
        loop {
            let packet = decoder.get_raw_packet().await?;
            if packet.id == CKeepAlive::to_id(version) {
                assert_eq!(packet.payload.as_ref().get_i64_be()?, marker);
                return Ok(packets);
            }
            packets.push(packet);
        }
    })
    .await?
}

/// Runs `read` on another thread. Returns `None` if it stays blocked, for example on a held lock.
pub fn read_on_other_thread<T: Send + 'static>(
    read: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let (started, wait_for_start) = std::sync::mpsc::channel();
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = started.send(());
        let _ = send.send(read());
    });
    // Starting the thread must not count as blocked.
    wait_for_start.recv().ok()?;
    receive.recv_timeout(std::time::Duration::from_secs(3)).ok()
}

pub async fn wait_for_java_packets(
    player: &puffkin_core::entity::player::Player,
    peer: &mut tokio::io::DuplexStream,
) -> Result<(), Box<dyn std::error::Error>> {
    use puffkin_data::packet::clientbound::play::KEEP_ALIVE;
    use puffkin_protocol::java::{client::play::CKeepAlive, packet_decoder::TCPNetworkDecoder};

    const MARKER_ID: i64 = i64::MIN;

    let client = player.client.java().ok_or("Expected Java client")?;
    let marker = client.serialize_packet(&CKeepAlive::new(MARKER_ID))?;
    if !client.try_enqueue_packet_data_unobserved(marker) {
        return Err("Could not queue the packet marker".into());
    }
    let mut decoder = TCPNetworkDecoder::new(peer);
    tokio::time::timeout(HANG_TIMEOUT, async {
        loop {
            let packet = decoder.get_raw_packet().await?;
            if packet.id == KEEP_ALIVE.0 && packet.payload.as_ref() == MARKER_ID.to_be_bytes() {
                return Ok(());
            }
        }
    })
    .await?
}

/// Builds a peer that only listens on loopback.
///
/// By default a peer also listens for mDNS on every interface, and Windows Firewall then asks the
/// user about each newly built test binary.
pub async fn loopback_peer(
    handler: Arc<dyn PeerConnectionEventHandler>,
) -> Result<Arc<dyn PeerConnection>, webrtc::error::Error> {
    let setting_engine = SettingEngineBuilder::new()
        .with_multicast_dns_mode(MulticastDnsMode::Disabled)
        .build();
    let peer = Box::pin(
        PeerConnectionBuilder::new()
            .with_setting_engine(setting_engine)
            .with_handler(handler)
            .with_udp_addrs(vec![SocketAddr::from((Ipv4Addr::LOCALHOST, 0))])
            .build(),
    )
    .await?;
    Ok(Arc::new(peer))
}

pub async fn bedrock_client(
    server: &Arc<Server>,
) -> Result<Arc<puffkin_core::net::bedrock::BedrockClient>, Box<dyn std::error::Error>> {
    use puffkin_core::net::{
        PacketRateLimiter,
        bedrock::{BedrockClient, nethernet::NetherNetSession},
    };

    struct TestPeerHandler;

    #[async_trait::async_trait]
    impl PeerConnectionEventHandler for TestPeerHandler {}

    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
    let peer = loopback_peer(Arc::new(TestPeerHandler)).await?;
    let (incoming, _) = tokio::sync::mpsc::channel(1);
    let session = Arc::new(NetherNetSession::new(peer, None, address, incoming));
    Ok(Arc::new(BedrockClient::new(
        1,
        session,
        address,
        Arc::default(),
        PacketRateLimiter::new(false, 0.0, 0.0),
        Arc::downgrade(server),
    )))
}

/// Takes the packets that wait to be sent to a [`bedrock_client`].
pub async fn bedrock_packets(
    client: &puffkin_core::net::bedrock::BedrockClient,
) -> Vec<bytes::Bytes> {
    let mut packets = Vec::new();
    let mut guard = client.outgoing_packet_queue_recv.lock().await;
    let queue = guard.as_mut().expect("the client does not send packets");
    while let Ok(packet) = queue.try_recv() {
        packets.push(packet.data);
    }
    packets
}

/// Makes a chunk's entities live, so its scheduled ticks run (vanilla `areEntitiesLoaded`).
/// Tests that insert chunks directly skip the async activation of the real loading path.
pub fn load_entities(world: &Arc<World>, pos: Vector2<i32>) {
    world.level.spawn_entity_generation(pos);
    if let Some(chunk) = world.level.get_entity_chunk_sync(&pos) {
        world.activate_entity_chunk(&chunk);
    }
}

#[must_use]
pub fn world(folder: &tempfile::TempDir, content: Content) -> Arc<World> {
    world_in_dimension(folder, Dimension::OVERWORLD.clone(), content)
}

#[must_use]
pub fn world_in_dimension(
    folder: &tempfile::TempDir,
    dimension: Dimension,
    content: Content,
) -> Arc<World> {
    let world = Arc::new(World::load(
        Level::from_root_folder(
            &LevelConfig::default(),
            folder.path().to_path_buf(),
            0,
            dimension.clone(),
        )
        .expect("open test level"),
        Arc::new(ArcSwap::from_pointee(LevelData::default(Seed(0)))),
        dimension,
        (content.blocks)(),
        content.mobs,
        Weak::new(),
    ));
    world.attach_level_hooks();
    world
}

pub async fn wait_for_entities(
    world: &World,
    chunk: Vector2<i32>,
) -> Result<(), tokio::time::error::Elapsed> {
    tokio::time::timeout(HANG_TIMEOUT, async {
        while !world.level.live_entity_chunk_positions().contains(&chunk) {
            tokio::task::yield_now().await;
        }
    })
    .await
}

pub async fn wait_until(
    timeout: std::time::Duration,
    mut condition: impl FnMut() -> bool,
) -> Result<(), &'static str> {
    let deadline = std::time::Instant::now() + timeout;
    while !condition() {
        if std::time::Instant::now() >= deadline {
            return Err("timed out waiting for chunk operation");
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    Ok(())
}

pub fn set_test_ticket(world: &World, chunk_pos: Vector2<i32>, add: bool) {
    use puffkin_world::chunk_system::ChunkLoading;

    let mut loading = world
        .level
        .chunk_loading
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if add {
        loading.add_ticket(chunk_pos, ChunkLoading::FULL_CHUNK_LEVEL);
    } else {
        loading.remove_ticket(chunk_pos, ChunkLoading::FULL_CHUNK_LEVEL);
    }
    loading.send_change();
}
