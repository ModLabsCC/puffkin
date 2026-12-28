use std::{collections::BTreeMap, error::Error, io::Cursor, sync::Arc};

use base64::prelude::*;
use futures::{SinkExt, StreamExt};
use puffkin_core::{
    content::Content,
    entity::{EntityBase, player::Player},
    net::{
        ClientPlatform, GameProfile, PlayerConfig,
        bedrock::{BedrockClient, skin::SkinLogin},
    },
    plugin::{
        player::{
            player_custom_payload::PlayerCustomPayloadEvent, player_join::PlayerJoinEvent,
            player_leave::PlayerLeaveEvent, player_login::PlayerLoginEvent,
        },
        server::server_tick_start::ServerTickStartEvent,
    },
    server::Server,
    world::World,
};
use puffkin_data::{
    dimension::Dimension,
    packet::{CURRENT_MC_VERSION, clientbound::play::CUSTOM_PAYLOAD},
};
use puffkin_nbt::{Nbt, deserializer::NbtReadHelperJava};
use puffkin_protocol::{
    Property,
    bedrock::server::login::ClientData,
    java::{client::play::CKeepAlive, packet_decoder::TCPNetworkDecoder},
    ser::NetworkReadExt,
};
use puffkin_test_support::{
    HANG_TIMEOUT, bedrock_client, java_sound_recipient, read_java_packets_through_marker,
    server_with, wait_until,
};
use puffkin_util::{GameMode, text::TextComponent};
use serde_json::{Value, json};
use tokio::{net::TcpListener, sync::mpsc};
use tokio_tungstenite::tungstenite::Message;
use uuid::Uuid;

use crate::{CHECK_INTERVAL, api::SkinApi, register_with_cache};

type TestResult = Result<(), Box<dyn Error>>;

const XUID: &str = "2535400000000000";

fn login() -> SkinLogin {
    SkinLogin {
        xuid: XUID.into(),
        token: "identity".into(),
        client_data: "skin".into(),
    }
}

/// An API that sends `answers` after a login. Returns its URL and the logins it gets.
async fn serve_api(
    answers: Vec<Value>,
) -> std::io::Result<(String, mpsc::UnboundedReceiver<Value>)> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let url = format!("ws://{}/ws", listener.local_addr()?);
    let (send, logins) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
            // The number of others who use the API can change before the login arrives.
            for count in 1..=2 {
                let ready = json!({"event_id": 0, "subscribers_count": count});
                socket.send(Message::text(ready.to_string())).await.unwrap();
            }
            let upload = socket.next().await.unwrap().unwrap().into_text().unwrap();
            send.send(serde_json::from_str(&upload).unwrap()).unwrap();
            for answer in &answers {
                socket
                    .send(Message::text(answer.to_string()))
                    .await
                    .unwrap();
            }
            let _ = socket.close(None).await;
        }
    });
    Ok((url, logins))
}

fn converted(xuid: &Value) -> Value {
    let data = json!({"value": "converted", "signature": "signed"});
    json!({"event_id": 3, "xuid": xuid, "success": true, "data": data})
}

#[tokio::test]
async fn the_api_only_gets_a_login_once_and_returns_the_skin_of_its_player() -> TestResult {
    let (url, mut logins) = serve_api(vec![
        json!({"event_id": 1, "position": 1}),
        converted(&XUID.parse::<u64>()?.into()),
    ])
    .await?;
    let textures = SkinApi::new(&url)?.convert(&login()).await?;
    assert_eq!(&*textures.name, "textures");
    assert_eq!(&*textures.value, "converted");
    assert_eq!(textures.signature.as_deref(), Some("signed"));
    let upload = json!({"token": "identity", "client_data": "skin"});
    assert_eq!(logins.try_recv()?, upload);
    assert!(logins.try_recv().is_err());

    let too_long = json!({"value": "a".repeat(32768), "signature": "signed"});
    for (answers, error) in [
        (vec![], "it closed the connection"),
        (vec![converted(&"1".into())], "it sent an invalid message"),
        (vec![json!({"event_id": 5, "message": "busy"})], "busy"),
        (
            vec![json!({"event_id": 3, "xuid": XUID, "success": false, "message": "bad skin"})],
            "bad skin",
        ),
        // Would disconnect every Java player.
        (
            vec![json!({"event_id": 3, "xuid": XUID, "success": true, "data": too_long})],
            "it sent an invalid message",
        ),
    ] {
        let (url, _logins) = serve_api(answers).await?;
        let result = SkinApi::new(&url)?.convert(&login()).await;
        assert_eq!(result.err().ok_or("no error")?.to_string(), error);
    }
    Ok(())
}

#[test]
fn logins_are_only_sent_encrypted() {
    for url in [
        "ws://example.com/ws",
        "http://127.0.0.1",
        "https://example.com",
        "",
    ] {
        assert!(SkinApi::new(url).is_err(), "{url}");
    }
    assert!(SkinApi::new("wss://example.com/ws").is_ok());
}

fn client_data() -> serde_json::Result<ClientData> {
    let geometry = include_bytes!("../assets/test/classic.json");
    serde_json::from_value(json!({
        "ClientRandomId": 1, "DeviceOS": 1, "DeviceId": "", "GameVersion": "",
        "LanguageCode": "en_US", "CurrentInputMode": 1, "DefaultInputMode": 1,
        "UIProfile": 0, "ServerAddress": "", "MaxViewDistance": 8,
        "SkinId": "own", "SkinImageWidth": 64, "SkinImageHeight": 64,
        "SkinData": BASE64_STANDARD.encode(vec![9; 64 * 64 * 4]),
        "SkinResourcePatch":
            BASE64_STANDARD.encode(r#"{"geometry":{"default":"geometry.test"}}"#),
        "SkinGeometryData": BASE64_STANDARD.encode(geometry),
        "SkinGeometryDataEngineVersion": BASE64_STANDARD.encode("1.12.0"),
    }))
}

/// Runs what happens when a Bedrock player joins, up to the join event.
async fn join(
    server: &Arc<Server>,
    world: &Arc<World>,
) -> Result<(Arc<Player>, Arc<BedrockClient>), Box<dyn Error>> {
    let client = bedrock_client(server).await?;
    client
        .client_data
        .store(Arc::new(Some(Arc::new(client_data()?))));
    client.skin_login.store(Some(Arc::new(login())));
    let player = Arc::new(Player::new(
        Arc::new(ClientPlatform::Bedrock(client.clone())),
        GameProfile {
            id: Uuid::new_v4(),
            name: "Bedrock".into(),
            properties: Arc::<Vec<Property>>::default().into(),
            profile_actions: None,
        },
        PlayerConfig::default(),
        world,
        GameMode::Survival,
    ));
    let events = &server.plugin_manager;
    let event = PlayerLoginEvent::new(player.clone(), TextComponent::empty());
    events.fire(server, event).await;
    assert!(server.admit_player(world, &player));
    Ok((player, client))
}

async fn announce(server: &Arc<Server>, player: &Arc<Player>) {
    let event = PlayerJoinEvent::new(player.clone(), TextComponent::empty());
    server.plugin_manager.fire(server, event).await;
}

/// Runs the ticks up to the next check.
async fn check(server: &Arc<Server>) {
    for tick in 0..CHECK_INTERVAL as i32 {
        let event = ServerTickStartEvent::new(tick);
        server.plugin_manager.fire(server, event).await;
    }
}

fn shown_textures(player: &Player) -> Option<Box<str>> {
    let properties = player.gameprofile.properties.load();
    Some(properties.first()?.value.clone())
}

async fn wait_for_textures(server: &Arc<Server>, player: &Player) -> Option<Box<str>> {
    let deadline = tokio::time::Instant::now() + HANG_TIMEOUT;
    while shown_textures(player).is_none() && tokio::time::Instant::now() < deadline {
        check(server).await;
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    shown_textures(player)
}

async fn server_with_api(
    folder: &tempfile::TempDir,
    api_url: String,
) -> Result<Arc<Server>, Box<dyn Error>> {
    let server = server_with(folder, Content::EMPTY, |config| {
        config.networking.bedrock.skins.api_url = api_url;
    })
    .await?;
    register_with_cache(&server, folder.path().join("skins"));
    Ok(server)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn java_players_see_a_converted_skin_that_is_converted_once() -> TestResult {
    let folder = tempfile::tempdir()?;
    let (url, mut logins) = serve_api(vec![converted(&XUID.into())]).await?;
    let server = server_with_api(&folder, url).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);

    let (player, client) = join(&server, &world).await?;
    assert_eq!(shown_textures(&player), None);
    announce(&server, &player).await;
    assert!(client.skin_login.load().is_none());
    let shown = wait_for_textures(&server, &player).await;
    assert_eq!(shown.as_deref(), Some("converted"));
    assert!(player.shows_own_bedrock_skin());

    // A skin of a plugin stays until the plugin removes it.
    let mut other = player.gameprofile.properties.load()[0].clone();
    other.value = "plugin".into();
    let properties = &player.gameprofile.properties;
    properties.store(Arc::new(vec![other]));
    check(&server).await;
    assert_eq!(shown_textures(&player).as_deref(), Some("plugin"));
    properties.store(Arc::default());
    check(&server).await;
    assert_eq!(shown_textures(&player).as_deref(), Some("converted"));

    let saved = folder.path().join("skins").join(format!("{XUID}.json"));
    wait_until(HANG_TIMEOUT, || saved.exists()).await?;
    assert!(!std::fs::read_to_string(&saved)?.contains("identity"));
    let event = PlayerLeaveEvent::new(player.clone(), TextComponent::empty());
    server.plugin_manager.fire(&server, event).await;
    client.close().await;

    let (player, client) = join(&server, &world).await?;
    assert_eq!(shown_textures(&player).as_deref(), Some("converted"));
    announce(&server, &player).await;
    client.await_tasks().await;
    assert!(logins.try_recv().is_ok());
    assert!(logins.try_recv().is_err());
    server.shutdown().await;
    Ok(())
}

/// The CPM packets that a Java player got since the last call, with their channels.
async fn cpm_packets(
    player: &Player,
    decoder: &mut TCPNetworkDecoder<tokio::io::BufReader<tokio::io::DuplexStream>>,
) -> Result<Vec<(Box<str>, Vec<u8>)>, Box<dyn Error>> {
    player.try_send_client_packet(&CKeepAlive::new(1));
    let mut packets = Vec::new();
    for packet in read_java_packets_through_marker(decoder, CURRENT_MC_VERSION, 1).await? {
        let mut payload = packet.payload.as_ref();
        if packet.id == CUSTOM_PAYLOAD.0 {
            let channel = payload.get_str()?;
            if channel.starts_with("cpm_net:") {
                packets.push((channel, payload.to_vec()));
            }
        }
    }
    Ok(packets)
}

async fn send_payload(server: &Arc<Server>, player: &Arc<Player>, channel: &str, data: &[u8]) {
    let data = data.to_vec().into();
    let event = PlayerCustomPayloadEvent::new(player.clone(), channel.into(), data);
    server.plugin_manager.fire(server, event).await;
}

fn show(world: &Arc<World>, player: &Arc<Player>, viewer: &Arc<Player>) {
    let entity: Arc<dyn EntityBase> = player.clone();
    world.entity_tracker.add_entity(&entity, world);
    let tracked = world.entity_tracker.get_tracked_entity(player.entity_id());
    tracked.unwrap().add_pairing(viewer);
}

/// Runs enough checks for models to be sent and returns them with the entity IDs of their players.
/// `None` stands for the normal skin.
async fn sent_models(
    server: &Arc<Server>,
    viewer: &Player,
    decoder: &mut TCPNetworkDecoder<tokio::io::BufReader<tokio::io::DuplexStream>>,
) -> Result<BTreeMap<i32, Option<Box<[i8]>>>, Box<dyn Error>> {
    for _ in 0..3 {
        check(server).await;
    }
    let mut models = BTreeMap::new();
    for (channel, payload) in cpm_packets(viewer, decoder).await? {
        assert_eq!(&*channel, "cpm_net:set_skin");
        let mut payload = payload.as_slice();
        let player = payload.get_var_int()?.0;
        // CPM reads the name of the compound too.
        assert!(payload.starts_with(&[0x0a, 0, 0]));
        let nbt = Nbt::read(&mut NbtReadHelperJava::new(Cursor::new(payload)))?;
        let model = nbt.get_byte_array("data").map(Into::into);
        assert!(models.insert(player, model).is_none());
    }
    Ok(models)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn players_with_cpm_get_the_models_of_those_they_see() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = server_with_api(&folder, String::new()).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let (viewer, peer) = java_sound_recipient(&server, &world, "Viewer")?;
    let (builder, _builder_peer) = java_sound_recipient(&server, &world, "Builder")?;
    let mut decoder = TCPNetworkDecoder::new(tokio::io::BufReader::new(peer));
    let (bedrock, client) = join(&server, &world).await?;
    for player in [&viewer, &builder, &bedrock] {
        announce(&server, player).await;
    }

    check(&server).await;
    assert!(cpm_packets(&viewer, &mut decoder).await?.is_empty());
    check(&server).await;
    check(&server).await;
    let [(channel, _)] = &cpm_packets(&viewer, &mut decoder).await?[..] else {
        return Err("expected one greeting".into());
    };
    assert_eq!(&**channel, "cpm_net:hello");
    send_payload(&server, &viewer, "cpm_net:hello", &[0]).await;
    let answer = cpm_packets(&viewer, &mut decoder).await?;
    assert_eq!(answer, [("cpm_net:get_skin".into(), vec![0])]);

    // The model of the Bedrock player is made now that someone can see it.
    check(&server).await;
    client.await_tasks().await;
    // A compound with the model in "data"
    let own_model = b"\x0a\0\0\x07\0\x04data\0\0\0\x05model\0";
    send_payload(&server, &builder, "cpm_net:set_skin", own_model).await;
    let models = sent_models(&server, &viewer, &mut decoder).await?;
    assert!(models.is_empty());

    show(&world, &builder, &viewer);
    show(&world, &bedrock, &viewer);
    let models = sent_models(&server, &viewer, &mut decoder).await?;
    assert_eq!(models.len(), 2);
    let of_builder = (
        builder.entity_id(),
        Some(b"model".map(u8::cast_signed).into()),
    );
    assert_eq!(models[&of_builder.0], of_builder.1);
    let of_bedrock = models[&bedrock.entity_id()].clone();
    // The first byte of every CPM file
    assert_eq!(of_bedrock.as_ref().ok_or("no model")?[0], 0x53);

    // The model goes away while a plugin shows another skin.
    let plugin = Property {
        name: "textures".into(),
        value: "plugin".into(),
        signature: None,
    };
    for (shown, expected) in [(vec![plugin], None), (Vec::new(), of_bedrock)] {
        bedrock.gameprofile.properties.store(Arc::new(shown));
        let models = sent_models(&server, &viewer, &mut decoder).await?;
        assert_eq!(models, BTreeMap::from([(bedrock.entity_id(), expected)]));
    }

    // The client asks again, with the halves of the ID in reverse.
    let (high, low) = builder.gameprofile.id.as_u64_pair();
    let request = [&low.to_be_bytes()[..], &high.to_be_bytes(), &[1]].concat();
    send_payload(&server, &viewer, "cpm_net:req_pl", &request).await;
    let models = sent_models(&server, &viewer, &mut decoder).await?;
    assert_eq!(models, BTreeMap::from([of_builder]));
    server.shutdown().await;
    Ok(())
}
