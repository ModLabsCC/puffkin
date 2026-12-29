use std::sync::{Arc, Mutex};

use puffkin_core::{
    entity::player::Player,
    net::{ClientPlatform, GameProfile, PlayerConfig},
};
use puffkin_data::dimension::Dimension;
use puffkin_protocol::RawPacket;
use puffkin_util::GameMode;

use crate::test_support::{bedrock_client, server};

#[tokio::test]
async fn a_packet_that_a_client_rejects_is_passed_on() -> Result<(), Box<dyn std::error::Error>> {
    static REJECTED: Mutex<Vec<(i32, String)>> = Mutex::new(Vec::new());

    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let client = bedrock_client(&server).await?;
    let profile = GameProfile {
        id: uuid::Uuid::new_v4(),
        name: "Bedrock".into(),
        properties: arc_swap::ArcSwap::default(),
        profile_actions: None,
    };
    let player = Arc::new(Player::new(
        Arc::new(ClientPlatform::Bedrock(client.clone())),
        profile,
        PlayerConfig::default(),
        &world,
        GameMode::Survival,
    ));
    server
        .rejected_packet_listener
        .set(|packet, reason| REJECTED.lock().unwrap().push((packet, reason.into())))
        .map_err(|_| "there already is a listener")?;

    // Malformed (0), ends the connection (2), packet 76. The numbers are zigzag encoded.
    let mut payload = vec![0, 4, 0x98, 1];
    payload.push(8);
    payload.extend(b"too many");
    let packet = RawPacket {
        id: 156,
        payload: payload.into(),
    };
    client.handle_play_packet(&player, &server, &packet)?;

    assert_eq!(*REJECTED.lock().unwrap(), [(76, "too many".to_owned())]);
    Ok(())
}
