use std::{net::Ipv4Addr, time::Duration};

use bytes::Bytes;
use puffkin_config::{AdvancedConfiguration, BasicConfiguration};
use puffkin_protocol::{
    ClientPacket, RawPacket, ServerPacket,
    codec::var_int::VarInt,
    java::{
        client::{config::CConfigKeepAlive, login::CSetCompression},
        packet_decoder::TCPNetworkDecoder,
        packet_encoder::TCPNetworkEncoder,
        server::config::{SConfigResourcePack, SKeepAlive},
    },
    packet::MultiVersionJavaPacket,
};
use puffkin_util::version::JavaMinecraftVersion;
use rsa::{Pkcs1v15Encrypt, RsaPublicKey, pkcs8::DecodePublicKey};
use tokio::io::DuplexStream;
use uuid::Uuid;

use super::*;
use crate::{
    data::VanillaData,
    net::{
        PacketRateLimiter,
        java::{JavaClient, resource_packs::ResourcePackFolder},
    },
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const SECRET: [u8; 16] = [7; 16];

/// An offline server that still encrypts, so no session server is involved.
async fn encrypting_server(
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
