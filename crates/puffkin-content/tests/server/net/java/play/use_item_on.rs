use crate::test_support;
use puffkin_core::entity::EntityBase;
use puffkin_data::Block;
use puffkin_data::BlockDirection;
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::packet::CURRENT_MC_VERSION;
use puffkin_data::packet::clientbound::play::BLOCK_UPDATE;
use puffkin_inventory::Inventory;
use puffkin_protocol::codec::var_int::VarInt;
use puffkin_protocol::java::client::play::CKeepAlive;
use puffkin_protocol::java::packet_decoder::TCPNetworkDecoder;
use puffkin_protocol::java::server::play::SUpdateSign;
use puffkin_protocol::java::server::play::SUseItemOn;
use puffkin_protocol::ser::NetworkReadExt;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
use puffkin_util::permission::PermissionLvl;
use puffkin_world::chunk::ChunkData;
use puffkin_world::world::BlockFlags;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sign_formatting_and_applicator_statistics() -> Result<(), Box<dyn std::error::Error>> {
    use puffkin_core::block::entities::sign::SignEntityRef;
    use puffkin_data::{packet::clientbound::play::OPEN_SIGN_EDITOR, statistic::StatisticCategory};
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&puffkin_data::dimension::Dimension::OVERWORLD);
    let (player, peer) = test_support::java_sound_recipient(&server, &world, "SignWriter")?;
    let pos = BlockPos::new(8, 64, 8);
    world
        .level
        .loaded_chunks
        .insert(pos.chunk_position(), ChunkData::empty_sync(0, 0));
    world.set_block_state(
        &pos.down(),
        Block::STONE.default_state.id,
        BlockFlags::NOTIFY_ALL,
    );
    player.set_client_loaded(true);
    player.permission_lvl.store(PermissionLvl::Four);
    player.teleport(Vector3::new(8.5, 64.0, 10.5), None, None, player.world());
    player.get_entity().set_rotation(180.0, 35.0);
    let client = player.client.java().ok_or("missing Java client")?;
    let packet = |position| SUseItemOn {
        hand: VarInt(0),
        position,
        face: VarInt(BlockDirection::Up.to_index().into()),
        cursor_pos: Vector3::new(0.5, 1.0, 0.5),
        inside_block: false,
        is_against_world_border: false,
        sequence: VarInt(1),
    };
    player
        .inventory()
        .set_stack(0, ItemStack::new(1, &Item::OAK_SIGN));
    client.handle_use_item_on(&player, &packet(pos.down()), &server)?;
    let mut decoder = TCPNetworkDecoder::new(tokio::io::BufReader::new(peer));
    assert!(client.try_send_packet(&CKeepAlive::new(1)));
    let packets =
        test_support::read_java_packets_through_marker(&mut decoder, CURRENT_MC_VERSION, 1).await?;
    let open = packets
        .iter()
        .position(|p| p.id == OPEN_SIGN_EDITOR.0)
        .ok_or("missing sign editor")?;
    assert!(packets[..open].iter().any(|p| p.id == BLOCK_UPDATE.0
        && p.payload.as_ref().get_block_pos(&CURRENT_MC_VERSION).ok() == Some(pos)));
    client.handle_sign_update(
        &player,
        &SUpdateSign {
            location: pos,
            is_front_text: true,
            line_1: "§Aaa§o§rΩ§x§§4終§",
            line_2: "",
            line_3: "",
            line_4: "",
        },
    );
    let live = world.get_block_entity(&pos).ok_or("missing sign")?;
    let sign = SignEntityRef::from_block_entity(&*live).ok_or("wrong sign type")?;
    assert_eq!(
        serde_json::from_str::<puffkin_util::text::TextComponent>(
            &sign.front_text().get_message(0, false)
        )?
        .get_text(),
        "aaΩ§x§終§"
    );
    player
        .inventory()
        .set_stack(0, ItemStack::new(2, &Item::RED_DYE));
    for _ in 0..2 {
        client.handle_use_item_on(&player, &packet(pos), &server)?;
        assert_eq!(
            player.get_stat(StatisticCategory::Used, i32::from(Item::RED_DYE.id)),
            1
        );
        assert_eq!(player.inventory().get_stack(0).item_count, 1);
    }
    Ok(())
}
