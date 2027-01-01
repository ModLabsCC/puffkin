use crate::test_support;
use puffkin_core::command::client_suggestions::send_c_commands_packet;
use puffkin_data::command_registry::{argument_type, suggestion_type};
use puffkin_data::custom_item;
use puffkin_data::item::Item;
use puffkin_data::packet::CURRENT_MC_VERSION;
use puffkin_data::packet::clientbound::play::{COMMAND_SUGGESTIONS, COMMANDS, SOUND};
use puffkin_data::sound::Sound;
use puffkin_protocol::codec::var_int::VarInt;
use puffkin_protocol::java::client::play::CKeepAlive;
use puffkin_protocol::java::packet_decoder::TCPNetworkDecoder;
use puffkin_protocol::java::server::play::{SChatCommand, SCommandSuggestion};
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

/// A client marks items that it doesn't know as a mistake, so it gets a second way to read them.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn clients_accept_items_that_only_the_server_knows() -> Result<(), Box<dyn std::error::Error>>
{
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&puffkin_data::dimension::Dimension::OVERWORLD);
    let (player, peer) = test_support::java_sound_recipient(&server, &world, "Giver")?;
    player.permission_lvl.store(PermissionLvl::Four);
    let client = player.client.java().ok_or("missing Java client")?;
    let mut decoder = TCPNetworkDecoder::new(tokio::io::BufReader::new(peer));
    custom_item::add("command_test:ruby", &Item::EMERALD, Vec::new(), None)?;

    send_c_commands_packet(&player, &server, &server.command_dispatcher.load());
    assert!(client.try_send_packet(&CKeepAlive::new(1)));
    let packets =
        test_support::read_java_packets_through_marker(&mut decoder, CURRENT_MC_VERSION, 1).await?;
    let commands = packets.iter().find(|packet| packet.id == COMMANDS.0);
    let payload = commands.ok_or("no commands")?.payload.as_ref();
    let arguments = |name: &str, parser: i32| {
        let mut argument = vec![name.len() as u8];
        argument.extend(name.as_bytes());
        argument.push(parser as u8);
        let nodes = payload.windows(argument.len());
        nodes.filter(|node| **node == argument).count()
    };
    for name in ["item", "tool", "item_predicate"] {
        let known = arguments(name, argument_type::ITEM_STACK)
            + arguments(name, argument_type::ITEM_PREDICATE);
        assert!(known > 0, "{name}");
        let custom = arguments(&format!("custom {name}"), argument_type::SCORE_HOLDER);
        assert_eq!(custom, known, "{name}");
    }
    Ok(())
}

/// Only the client knows the sounds and post effects of its resource packs.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn clients_suggest_what_their_packs_have() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&puffkin_data::dimension::Dimension::OVERWORLD);
    let (player, peer) = test_support::java_sound_recipient(&server, &world, "Listener")?;
    player.permission_lvl.store(PermissionLvl::Four);
    let client = player.client.java().ok_or("missing Java client")?;
    let mut decoder = TCPNetworkDecoder::new(tokio::io::BufReader::new(peer));

    send_c_commands_packet(&player, &server, &server.command_dispatcher.load());
    for command in [
        "playsound mypack:block.stone.break ui @s",
        "playsound block.stone.break ui @s",
    ] {
        client
            .handle_chat_command(&player, &server, &SChatCommand { command })
            .await;
    }
    assert!(client.try_send_packet(&CKeepAlive::new(1)));
    let packets =
        test_support::read_java_packets_through_marker(&mut decoder, CURRENT_MC_VERSION, 1).await?;

    let commands = packets
        .iter()
        .find(|packet| packet.id == COMMANDS.0)
        .ok_or("no commands")?;
    let suggesting = |name: &str, suggestions: i32| {
        let mut argument = vec![name.len() as u8];
        argument.extend(name.as_bytes());
        argument.extend([argument_type::RESOURCE_LOCATION as u8, suggestions as u8]);
        let nodes = commands.payload.windows(argument.len());
        nodes.filter(|node| **node == argument).count()
    };
    // `/playsound`, `/stopsound @s *` and `/stopsound @s` with each of the 11 categories
    assert_eq!(suggesting("sound", suggestion_type::AVAILABLE_SOUNDS), 13);
    assert_eq!(suggesting("posteffect", suggestion_type::POST_EFFECTS), 2);

    let mut sounds = packets.iter().filter(|packet| packet.id == SOUND.0);
    let mut of_pack = sounds
        .next()
        .ok_or("no sound of the pack")?
        .payload
        .as_ref();
    assert_eq!(of_pack.get_var_int()?.0, 0);
    assert_eq!(of_pack.get_str_borrowed()?, "mypack:block.stone.break");
    let mut vanilla = sounds.next().ok_or("no vanilla sound")?.payload.as_ref();
    assert_eq!(vanilla.get_var_int()?.0, Sound::BlockStoneBreak as i32 + 1);
    Ok(())
}
