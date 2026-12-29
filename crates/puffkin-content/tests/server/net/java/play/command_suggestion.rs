use crate::test_support;
use puffkin_data::packet::CURRENT_MC_VERSION;
use puffkin_data::packet::clientbound::play::COMMAND_SUGGESTIONS;
use puffkin_protocol::codec::var_int::VarInt;
use puffkin_protocol::java::client::play::CKeepAlive;
use puffkin_protocol::java::packet_decoder::TCPNetworkDecoder;
use puffkin_protocol::java::server::play::SCommandSuggestion;
use puffkin_protocol::ser::{NetworkReadExt, NetworkReadSliceExt};
use puffkin_util::permission::PermissionLvl;

/// Clients ask for the items in commands, and replace the characters that the answer names.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn items_are_suggested_where_they_belong() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&puffkin_data::dimension::Dimension::OVERWORLD);
    let (player, peer) = test_support::java_sound_recipient(&server, &world, "Typist")?;
    player.permission_lvl.store(PermissionLvl::Four);
    let client = player.client.java().ok_or("missing Java client")?;
    let mut decoder = TCPNetworkDecoder::new(tokio::io::BufReader::new(peer));

    for (marker, (command, start, length, expected)) in (1..).zip([
        ("/give @s stic", 9, 4, "minecraft:stick"),
        ("/give @s stone[dam", 15, 3, "minecraft:damage="),
        ("/clear @s #log", 11, 3, "minecraft:logs"),
        // Command blocks send no slash
        ("give @s stone[dam", 14, 3, "minecraft:damage="),
        ("giv", 0, 3, "give"),
        // Characters outside the BMP count twice
        ("/give \"😀\" stic", 11, 4, "minecraft:stick"),
    ]) {
        let id = VarInt(marker as i32);
        client.handle_command_suggestion(&player, &SCommandSuggestion { id, command }, &server);
        assert!(client.try_send_packet(&CKeepAlive::new(marker)));
        let packets = test_support::read_java_packets_through_marker(
            &mut decoder,
            CURRENT_MC_VERSION,
            marker,
        )
        .await?;
        let answer = packets
            .iter()
            .find(|packet| packet.id == COMMAND_SUGGESTIONS.0)
            .ok_or("no answer")?;
        let mut payload = answer.payload.as_ref();
        assert_eq!(payload.get_var_int()?, id);
        let range = (payload.get_var_int()?.0, payload.get_var_int()?.0);
        assert_eq!(range, (start, length), "{command}");
        let count = payload.get_var_int()?.0;
        let mut texts = Vec::new();
        for _ in 0..count {
            texts.push(payload.get_str_borrowed()?);
            assert!(!payload.get_bool()?);
        }
        assert!(texts.contains(&expected), "{command}: {texts:?}");
    }
    Ok(())
}
