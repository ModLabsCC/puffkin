use std::{net::Ipv4Addr, time::Duration};

use bytes::Bytes;
use puffkin_config::{AdvancedConfiguration, BasicConfiguration};
use puffkin_protocol::{
    ClientPacket, RawPacket, ServerPacket,
    codec::var_int::VarInt,
    java::{
        client::{
            config::CConfigKeepAlive,
            login::CSetCompression,
            play::{CAddResourcePack, CRemoveResourcePack, CStoreCookie, CTransfer},
        },
        packet_decoder::TCPNetworkDecoder,
        packet_encoder::TCPNetworkEncoder,
        server::{
            config::{SConfigResourcePack, SKeepAlive},
            login::SLoginAcknowledged,
        },
    },
    packet::MultiVersionJavaPacket,
    ser::{NetworkReadExt, NetworkReadSliceExt},
};
use puffkin_util::version::JavaMinecraftVersion;
use rsa::{Pkcs1v15Encrypt, RsaPublicKey, pkcs8::DecodePublicKey};
use tokio::io::DuplexStream;
use uuid::Uuid;

use super::*;
use crate::{
    data::VanillaData,
    net::{
        PacketRateLimiter, PlayerConfig,
        java::{JavaClient, resource_packs::ResourcePackFolder},
    },
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const SECRET: [u8; 16] = [7; 16];

/// An offline server that still encrypts, so no session server is involved.
pub async fn encrypting_server(
    folder: &tempfile::TempDir,
) -> Result<Arc<Server>, Box<dyn std::error::Error>> {
    let basic = BasicConfiguration {
        default_level_name: folder.path().to_string_lossy().into_owned(),
        allow_nether: false,
        allow_end: false,
        ..Default::default()
    };
    let mut advanced = AdvancedConfiguration::default();
    advanced.networking.java.online_mode = false;
    advanced.networking.java.encryption = true;
    advanced.networking.bedrock.online_mode = false;
    Ok(Server::new(
        basic,
        advanced,
        VanillaData::default(),
        Vec::new(),
        crate::content::Content::EMPTY,
    )
    .await?)
}

/// A connection of a `version` client in the login state, and what its client receives.
fn login_connection(
    server: &Arc<Server>,
    version: JavaMinecraftVersion,
) -> (PendingConnection, TCPNetworkDecoder<DuplexStream>) {
    let (transport, peer) = tokio::io::duplex(1 << 16);
    let (read, write) = tokio::io::split(transport);
    let connection = PendingConnection::from_transport(
        Box::new(read),
        Box::new(write),
        (Ipv4Addr::LOCALHOST, 0).into(),
        0,
        PacketRateLimiter::new(false, 0.0, 0.0),
        Arc::downgrade(server),
    );
    connection.version.store(version);
    connection.connection_state.store(ConnectionState::Login);
    (connection, TCPNetworkDecoder::new(peer))
}

async fn receive(
    client: &mut TCPNetworkDecoder<DuplexStream>,
) -> Result<RawPacket, Box<dyn std::error::Error>> {
    Ok(tokio::time::timeout(Duration::from_secs(10), client.get_raw_packet()).await??)
}

/// `packet` as it reaches core, in `layout`.
fn serverbound<P: ClientPacket + MultiVersionJavaPacket>(
    packet: &P,
    layout: JavaMinecraftVersion,
) -> Result<RawPacket, Box<dyn std::error::Error>> {
    let mut payload = Vec::new();
    packet.write_packet_data(&mut payload, &layout)?;
    Ok(RawPacket {
        id: P::to_id(layout),
        payload: Bytes::from(payload),
    })
}

/// Clients before 26.4 log in with RSA and a verify token, in the 26.3 layout.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn clients_before_26_4_log_in_with_rsa() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = encrypting_server(&folder).await?;
    let (mut connection, mut client) = login_connection(&server, JavaMinecraftVersion::V_26_3);

    let start = SLoginStart {
        name: "Steve".into(),
        uuid: Uuid::from_u128(1),
    };
    let start = serverbound(&start, CURRENT_MC_VERSION)?;
    assert!(connection.handle_packet(&server, &start).await?.is_none());

    let packet = receive(&mut client).await?;
    assert_eq!(packet.id, CEncryptionRequest::to_id(CURRENT_MC_VERSION));
    let mut payload = &packet.payload[..];
    let request = CEncryptionRequest::read(&mut payload, &JavaMinecraftVersion::V_26_3)?;
    assert!(payload.is_empty());
    assert_eq!(request.verify_token.len(), 4);

    let key = RsaPublicKey::from_public_key_der(request.public_key)?;
    let encrypt = |data: &[u8]| key.encrypt(&mut rand::rng(), Pkcs1v15Encrypt, data);
    let response = SEncryptionResponse::Rsa {
        shared_secret: encrypt(&SECRET)?.into_boxed_slice(),
        verify_token: encrypt(request.verify_token)?.into_boxed_slice(),
    };
    let response = serverbound(&response, JavaMinecraftVersion::V_26_3)?;
    assert!(
        connection
            .handle_packet(&server, &response)
            .await?
            .is_none()
    );
    assert!(!connection.is_closed());
    assert!(connection.login_success_sent);

    // What follows is encrypted with the shared secret.
    client.set_encryption(&SECRET, &SECRET)?;
    assert_eq!(
        receive(&mut client).await?.id,
        CSetCompression::to_id(CURRENT_MC_VERSION)
    );

    for world in server.worlds.load().iter() {
        world.level.shutdown().await;
    }
    Ok(())
}

/// The client must not learn from the rejection how its data decrypted.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rsa_rejections_look_the_same() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = encrypting_server(&folder).await?;

    let mut rejections = Vec::new();
    for case in ["token size", "token value", "secret size", "secret length"] {
        let (mut connection, mut client) = login_connection(&server, JavaMinecraftVersion::V_26_3);
        let start = SLoginStart {
            name: "Steve".into(),
            uuid: Uuid::from_u128(1),
        };
        let start = serverbound(&start, CURRENT_MC_VERSION)?;
        assert!(connection.handle_packet(&server, &start).await?.is_none());
        let packet = receive(&mut client).await?;
        let request =
            CEncryptionRequest::read(&mut &packet.payload[..], &JavaMinecraftVersion::V_26_3)?;

        let key = RsaPublicKey::from_public_key_der(request.public_key)?;
        let encrypt = |data: &[u8]| key.encrypt(&mut rand::rng(), Pkcs1v15Encrypt, data);
        // Not as long as the key; the RSA crate hides invalid padding itself.
        let invalid = vec![0];
        let token = encrypt(request.verify_token)?;
        let (shared_secret, verify_token) = match case {
            "token size" => (encrypt(&SECRET)?, invalid),
            "token value" => (encrypt(&SECRET)?, encrypt(b"wrong")?),
            "secret size" => (invalid, token),
            _ => (encrypt(&SECRET[1..])?, token),
        };
        let response = SEncryptionResponse::Rsa {
            shared_secret: shared_secret.into_boxed_slice(),
            verify_token: verify_token.into_boxed_slice(),
        };
        let response = serverbound(&response, JavaMinecraftVersion::V_26_3)?;
        assert!(matches!(
            connection.handle_packet(&server, &response).await?,
            Some(PacketHandlerResult::Stop)
        ));
        let rejection = receive(&mut client).await?;
        rejections.push((case, rejection.id, rejection.payload));
    }
    for (case, id, payload) in &rejections {
        assert_eq!(
            (id, payload),
            (&rejections[0].1, &rejections[0].2),
            "{case}"
        );
    }

    for world in server.worlds.load().iter() {
        world.level.shutdown().await;
    }
    Ok(())
}

/// Current clients keep the key exchange and its layout.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn current_clients_get_the_key_exchange() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = encrypting_server(&folder).await?;
    let (mut connection, mut client) = login_connection(&server, CURRENT_MC_VERSION);

    let start = SLoginStart {
        name: "Steve".into(),
        uuid: Uuid::from_u128(1),
    };
    let start = serverbound(&start, CURRENT_MC_VERSION)?;
    assert!(connection.handle_packet(&server, &start).await?.is_none());

    let packet = receive(&mut client).await?;
    let mut payload = &packet.payload[..];
    let request = CEncryptionRequest::read(&mut payload, &CURRENT_MC_VERSION)?;
    assert!(payload.is_empty());
    assert!(request.verify_token.is_empty());
    assert!(connection.session_key_exchange.is_some());

    for world in server.worlds.load().iter() {
        world.level.shutdown().await;
    }
    Ok(())
}

/// The client loads the packs one after another and reports each one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn joining_waits_for_every_resource_pack() -> TestResult {
    const ACCEPTED: i32 = 3;
    const DOWNLOADED: i32 = 4;
    const SUCCESSFULLY_LOADED: i32 = 0;

    let folder = tempfile::tempdir()?;
    let packs = tempfile::tempdir()?;
    for name in ["a.zip", "b.zip"] {
        let mut zip = zip::ZipWriter::new(std::fs::File::create(packs.path().join(name))?);
        zip.start_file("pack.mcmeta", zip::write::SimpleFileOptions::default())?;
        std::io::Write::write_all(&mut zip, br#"{"pack":{}}"#)?;
        zip.finish()?;
    }
    let server = crate::test_support::server(&folder).await?;
    let resource_packs = ResourcePackFolder::new(packs.path().to_path_buf());
    assert!(server.resource_packs.set(resource_packs).is_ok());

    for (version, count) in [
        (CURRENT_MC_VERSION, 2),
        // Has no pack IDs and room for one pack
        (JavaMinecraftVersion::V_1_20_2, 1),
    ] {
        let (mut connection, mut client) = login_connection(&server, version);
        tokio::spawn(async move { while client.get_raw_packet().await.is_ok() {} });
        connection.login_success_sent = true;
        connection.handle_login_acknowledged(&server).await;
        let ids = connection.awaited_resource_packs.clone();
        assert_eq!(ids.len(), count);
        for id in ids {
            for result in [ACCEPTED, DOWNLOADED, SUCCESSFULLY_LOADED] {
                assert!(!connection.known_packs_started);
                let response = SConfigResourcePack {
                    uuid: if count == 1 { Uuid::nil() } else { id },
                    result: VarInt(result),
                };
                connection
                    .handle_resource_pack_response(&server, response)
                    .await;
            }
        }
        assert!(connection.known_packs_started);
    }

    for world in server.worlds.load().iter() {
        world.level.shutdown().await;
    }
    Ok(())
}

/// Clients leave after 30 seconds without data, and large packs take longer than that.
#[tokio::test(start_paused = true)]
async fn silent_clients_are_kept_alive_while_they_answer() -> TestResult {
    let (transport, peer) = tokio::io::duplex(1 << 16);
    let (read, write) = tokio::io::split(transport);
    let mut connection = PendingConnection::from_transport(
        Box::new(read),
        Box::new(write),
        (Ipv4Addr::LOCALHOST, 0).into(),
        0,
        PacketRateLimiter::new(false, 0.0, 0.0),
        std::sync::Weak::new(),
    );
    connection.connection_state.store(ConnectionState::Config);
    let (read, write) = tokio::io::split(peer);
    let mut client = TCPNetworkDecoder::new(read);
    let mut answers = TCPNetworkEncoder::new(write);

    let start = tokio::time::Instant::now();
    for _ in 0..3 {
        let answer = async {
            let packet =
                tokio::time::timeout(Duration::from_secs(20), client.get_raw_packet()).await??;
            assert_eq!(packet.id, CConfigKeepAlive::to_id(CURRENT_MC_VERSION));
            let mut answer = Vec::new();
            let keep_alive = SKeepAlive { keep_alive_id: 0 };
            JavaClient::write_packet_for_version(&keep_alive, CURRENT_MC_VERSION, &mut answer)?;
            answers.write_packet(answer.into()).await?;
            answers.flush().await?;
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let (packet, answered) = tokio::join!(connection.get_packet(), answer);
        answered?;
        assert!(packet.is_some_and(|packet| packet.id == SKeepAlive::to_id(CURRENT_MC_VERSION)));
    }
    assert_eq!(start.elapsed(), Duration::from_secs(45));

    assert!(connection.get_packet().await.is_none());
    assert_eq!(start.elapsed(), Duration::from_secs(75));
    Ok(())
}

/// Before 26.4 a client compresses as soon as it is told to, and it answers the request at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn older_clients_can_answer_the_cookie_request() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = crate::test_support::server(&folder).await?;
    let compression = server
        .advanced_config
        .networking
        .java
        .compression
        .info
        .clone();

    let (transport, peer) = tokio::io::duplex(1 << 16);
    let (read, write) = tokio::io::split(transport);
    let mut connection = PendingConnection::from_transport(
        Box::new(read),
        Box::new(write),
        (Ipv4Addr::LOCALHOST, 0).into(),
        0,
        PacketRateLimiter::new(false, 0.0, 0.0),
        Arc::downgrade(&server),
    );
    connection.version.store(JavaMinecraftVersion::V_1_21_11);
    connection.connection_state.store(ConnectionState::Transfer);
    connection.requested_compression = Some(compression.clone());
    let profile = GameProfile {
        id: Uuid::from_u128(1),
        name: "Steve".into(),
        properties: ArcSwap::default(),
        profile_actions: None,
    };
    assert!(connection.finish_login(&server, &profile).await.is_none());

    let (read, write) = tokio::io::split(peer);
    let mut client = TCPNetworkDecoder::new(read);
    let mut answers = TCPNetworkEncoder::new(write);
    loop {
        let packet =
            tokio::time::timeout(Duration::from_secs(10), client.get_raw_packet()).await??;
        if packet.id == CSetCompression::to_id(CURRENT_MC_VERSION) {
            client.set_compression(compression.threshold as usize);
            answers.set_compression((compression.threshold as usize, compression.level));
        } else if packet.id == CLoginCookieRequest::to_id(CURRENT_MC_VERSION) {
            let answer = SLoginCookieResponse {
                key: PACK_COOKIE,
                payload: None,
            };
            let mut data = Vec::new();
            JavaClient::write_packet_for_version(&answer, CURRENT_MC_VERSION, &mut data)?;
            answers.write_packet(data.into()).await?;
            answers.flush().await?;
        } else {
            assert_eq!(packet.id, CLoginSuccess::to_id(CURRENT_MC_VERSION));
            break;
        }
    }
    let answer = connection.get_packet().await.ok_or("no answer")?;
    assert_eq!(answer.id, SLoginCookieResponse::to_id(CURRENT_MC_VERSION));
    connection.handle_packet(&server, &answer).await?;
    assert!(!connection.awaiting_pack_cookie);

    server.shutdown().await;
    Ok(())
}

/// What a client keeps when it is sent from one server to another.
#[derive(Default)]
struct TravellingClient {
    cookie: Option<Vec<u8>>,
    /// ID and SHA-1. Later ones are on top.
    packs: Vec<(Uuid, String)>,
    /// How many packs it had to load.
    loaded: usize,
}

impl TravellingClient {
    /// `ServerPackManager.pushNewPack`.
    fn push(&mut self, mut packet: &[u8]) -> Result<Uuid, Box<dyn std::error::Error>> {
        let id = packet.get_uuid()?;
        let _url = packet.get_str_borrowed()?;
        let sha1 = packet.get_str_borrowed()?;
        self.packs.retain(|(known, _)| *known != id);
        self.packs.push((id, sha1.to_owned()));
        self.loaded += 1;
        Ok(id)
    }

    fn pop(&mut self, mut packet: &[u8]) -> TestResult {
        let id = packet.get_bool()?.then(|| packet.get_uuid()).transpose()?;
        self.packs
            .retain(|(known, _)| id.is_some_and(|id| *known != id));
        Ok(())
    }

    fn store_cookie(&mut self, mut packet: &[u8]) -> TestResult {
        assert_eq!(packet.get_str_borrowed()?, PACK_COOKIE);
        let length = packet.get_var_int()?.0 as usize;
        assert_eq!(packet.len(), length);
        self.cookie = Some(packet.to_vec());
        Ok(())
    }

    fn hashes(&self) -> Vec<&str> {
        self.packs.iter().map(|(_, sha1)| sha1.as_str()).collect()
    }

    /// Joins until the server goes on with the registries. `address` and `port` are those in the
    /// handshake.
    async fn join(
        &mut self,
        server: &Arc<Server>,
        (address, port): (&str, u16),
        state: ConnectionState,
    ) -> Result<(JavaClient, TCPNetworkDecoder<DuplexStream>), Box<dyn std::error::Error>> {
        let (mut connection, mut client) = login_connection(server, CURRENT_MC_VERSION);
        connection.connection_state.store(state);
        connection.server_address = address.to_owned();
        connection.server_port = port;
        let profile = GameProfile {
            id: Uuid::from_u128(1),
            name: "Steve".into(),
            properties: ArcSwap::default(),
            profile_actions: None,
        };
        assert!(connection.finish_login(server, &profile).await.is_none());
        loop {
            let packet = receive(&mut client).await?;
            if packet.id == CLoginSuccess::to_id(CURRENT_MC_VERSION) {
                break;
            }
            assert_eq!(packet.id, CLoginCookieRequest::to_id(CURRENT_MC_VERSION));
            let answer = SLoginCookieResponse {
                key: PACK_COOKIE,
                payload: self.cookie.as_deref(),
            };
            let answer = serverbound(&answer, CURRENT_MC_VERSION)?;
            connection.handle_packet(server, &answer).await?;
        }
        let acknowledged = RawPacket {
            id: SLoginAcknowledged::to_id(CURRENT_MC_VERSION),
            payload: Bytes::new(),
        };
        connection.handle_packet(server, &acknowledged).await?;
        loop {
            let packet = receive(&mut client).await?;
            if packet.id == CConfigAddResourcePack::to_id(CURRENT_MC_VERSION) {
                let answer = SConfigResourcePack {
                    uuid: self.push(&packet.payload)?,
                    result: VarInt(0),
                };
                let answer = serverbound(&answer, CURRENT_MC_VERSION)?;
                connection.handle_packet(server, &answer).await?;
            } else if packet.id == CConfigRemoveResourcePack::to_id(CURRENT_MC_VERSION) {
                self.pop(&packet.payload)?;
            } else if packet.id == CConfigStoreCookie::to_id(CURRENT_MC_VERSION) {
                self.store_cookie(&packet.payload)?;
            } else if packet.id == CKnownPacks::to_id(CURRENT_MC_VERSION) {
                break;
            }
        }
        connection.connection_state.store(ConnectionState::Play);
        let mut connection = JavaClient::from_pending(connection, profile, PlayerConfig::default());
        connection.start_outgoing_packet_task();
        Ok((connection, client))
    }

    /// Handles everything that the server sent so far, and leaves.
    async fn leave(
        &mut self,
        (connection, mut client): (JavaClient, TCPNetworkDecoder<DuplexStream>),
        target: &str,
        port: u16,
    ) -> TestResult {
        connection.send_pack_cookie(target, port);
        connection.try_send_packet(&CTransfer::new(target, VarInt(i32::from(port))));
        loop {
            let packet = receive(&mut client).await?;
            if packet.id == CAddResourcePack::to_id(CURRENT_MC_VERSION) {
                self.push(&packet.payload)?;
            } else if packet.id == CRemoveResourcePack::to_id(CURRENT_MC_VERSION) {
                self.pop(&packet.payload)?;
            } else if packet.id == CStoreCookie::to_id(CURRENT_MC_VERSION) {
                self.store_cookie(&packet.payload)?;
            } else if packet.id == CTransfer::to_id(CURRENT_MC_VERSION) {
                connection.close();
                return Ok(());
            }
        }
    }
}

/// Clients keep their packs when they are sent on, but load each one again that they are offered.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn transferred_players_only_load_packs_they_do_not_have() -> TestResult {
    use ConnectionState::{Login, Transfer};

    const LOBBY: (&str, u16) = ("lobby.example.com", 25565);
    const GAME: (&str, u16) = ("game.example.com", 25565);
    /// The game server is behind an SRV record.
    const GAME_HANDSHAKE: (&str, u16) = ("10.0.0.2?_o=game.example.com%3A25565", 25570);

    let files = tempfile::tempdir()?;
    let mut hashes = std::collections::HashMap::new();
    for name in ["a", "b", "c"] {
        let path = files.path().join(name);
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&path)?);
        zip.start_file("pack.mcmeta", zip::write::SimpleFileOptions::default())?;
        let metadata = format!(r#"{{"pack":{{"description":"{name}"}}}}"#);
        std::io::Write::write_all(&mut zip, metadata.as_bytes())?;
        zip.finish()?;
        let hash = <sha1::Sha1 as sha1::Digest>::digest(std::fs::read(&path)?);
        hashes.insert(name, hex::encode(hash));
    }
    let hashes =
        |names: &[&str]| -> Vec<_> { names.iter().map(|name| hashes[name].clone()).collect() };
    let mut servers = Vec::new();
    for _ in 0..2 {
        let (world, packs) = (tempfile::tempdir()?, tempfile::tempdir()?);
        for name in ["a", "b"] {
            std::fs::copy(
                files.path().join(name),
                packs.path().join(format!("{name}.zip")),
            )?;
        }
        let server = crate::test_support::server(&world).await?;
        let folder = ResourcePackFolder::new(packs.path().to_path_buf());
        assert!(server.resource_packs.set(folder).is_ok());
        servers.push((server, packs, world));
    }
    let (lobby, _, _) = &servers[0];
    let (game, game_packs, _) = &servers[1];

    let mut client = TravellingClient::default();
    let connection = client.join(lobby, LOBBY, Login).await?;
    assert_eq!(
        (client.loaded, client.hashes()),
        (2, hashes(&["a", "b"]).iter().map(String::as_str).collect())
    );

    // There and back with the same packs
    client.leave(connection, GAME.0, GAME.1).await?;
    let connection = client.join(game, GAME_HANDSHAKE, Transfer).await?;
    assert_eq!(client.loaded, 2);
    client.leave(connection, LOBBY.0, LOBBY.1).await?;
    let connection = client.join(lobby, LOBBY, Transfer).await?;
    assert_eq!(client.loaded, 2);

    // One pack is missing there, and one does not belong there
    std::fs::remove_file(game_packs.path().join("a.zip"))?;
    std::fs::copy(files.path().join("c"), game_packs.path().join("c.zip"))?;
    client.leave(connection, GAME.0, GAME.1).await?;
    let connection = client.join(game, GAME_HANDSHAKE, Transfer).await?;
    assert_eq!(client.loaded, 3);
    assert_eq!(client.hashes(), hashes(&["b", "c"]));

    // It was not told to load b here, but has to get rid of it
    std::fs::copy(files.path().join("a"), game_packs.path().join("b.zip"))?;
    connection.0.update_resource_packs(game).await;

    // A server that does not know the cookie can send packs of its own
    client
        .leave(connection, "elsewhere.example.com", 25565)
        .await?;
    assert_eq!(client.loaded, 5);
    assert_eq!(client.hashes(), hashes(&["a", "c"]));
    client.packs.push((Uuid::from_u128(1), "f".repeat(40)));
    let connection = client.join(lobby, LOBBY, Transfer).await?;
    assert_eq!(client.loaded, 7);
    assert_eq!(client.hashes(), hashes(&["a", "b"]));

    // Everybody else gets everything, even with a cookie
    client.leave(connection, LOBBY.0, LOBBY.1).await?;
    client.join(lobby, LOBBY, Login).await?;
    assert_eq!(client.loaded, 9);

    for (server, _, _) in &servers {
        server.shutdown().await;
    }
    Ok(())
}
