use crate::test_support;
use puffkin_core::custom_container::ContainerKind;
use puffkin_core::entity::EntityBase;
use puffkin_core::entity::player::Player;
use puffkin_core::plugin::api::events::EventPriority;
use puffkin_core::plugin::block::block_place::BlockPlaceEvent;
use puffkin_core::plugin::player::player_interact_event::PlayerInteractEvent;
use puffkin_core::plugin::{BoxFuture, EventRwHandler};
use puffkin_core::server::Server;
use puffkin_core::world::World;
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::packet::CURRENT_MC_VERSION;
use puffkin_data::packet::clientbound::play::{BLOCK_UPDATE, SET_PLAYER_INVENTORY};
use puffkin_data::screen::WindowType;
use puffkin_data::{Block, BlockDirection};
use puffkin_inventory::Inventory;
use puffkin_inventory::player::player_inventory::PlayerInventory;
use puffkin_protocol::codec::var_int::VarInt;
use puffkin_protocol::java::client::play::CKeepAlive;
use puffkin_protocol::java::packet_decoder::TCPNetworkDecoder;
use puffkin_protocol::java::server::play::{SUpdateSign, SUseItem, SUseItemOn};
use puffkin_protocol::ser::NetworkReadExt;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
use puffkin_util::permission::PermissionLvl;
use puffkin_util::text::TextComponent;
use puffkin_util::{GameMode, Hand};
use puffkin_world::chunk::ChunkData;
use puffkin_world::world::BlockFlags;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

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

/// A client doesn't know what a cauldron opens. It sends the click for both hands, and uses what they
/// hold.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_click_opens_the_container_of_a_plugin_once() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&puffkin_data::dimension::Dimension::OVERWORLD);
    let (player, _peer) = test_support::java_sound_recipient(&server, &world, "Smith")?;
    let pos = BlockPos::new(8, 64, 8);
    let chunk = ChunkData::empty_sync(0, 0);
    let chunks = &world.level.loaded_chunks;
    chunks.insert(pos.chunk_position(), chunk);
    let cauldron = Block::CAULDRON.default_state.id;
    world.set_block_state(&pos, cauldron, BlockFlags::NOTIFY_ALL);
    let kind = ContainerKind::new(
        "example:crucible".to_owned(),
        TextComponent::text("Crucible"),
        WindowType::Hopper,
        Vec::new(),
    )?;
    server.container_kinds.register("example", kind)?;
    let container = world.place_container(pos, "example:crucible")?;
    player.set_client_loaded(true);
    let entity = player.get_entity();
    entity.set_pos(Vector3::new(8.5, 64.0, 10.5));
    let pearls = ItemStack::new(3, &Item::ENDER_PEARL);
    player.inventory().set_held_item(pearls.clone());
    let off_hand = PlayerInventory::OFF_HAND_SLOT;
    player.inventory().set_stack(off_hand, pearls);

    let client = player.client.java().ok_or("missing Java client")?;
    let mut opened = Vec::new();
    for hand in [Hand::Right, Hand::Left] {
        let hand = VarInt(i32::from(hand.packet_id()));
        let click = SUseItemOn {
            hand,
            position: pos,
            face: VarInt(BlockDirection::Up.to_index().into()),
            cursor_pos: Vector3::new(0.5, 1.0, 0.5),
            inside_block: false,
            is_against_world_border: false,
            sequence: VarInt(1),
        };
        client.handle_use_item_on(&player, &click, &server)?;
        let use_item = SUseItem {
            hand,
            sequence: VarInt(2),
            yaw: 0.0,
            pitch: 0.0,
        };
        client.handle_use_item(&player, &use_item, &server);
        opened.push(player.screen_handler_sync_id.load(Ordering::Relaxed));
    }
    assert_eq!(opened[0], opened[1]);
    assert_eq!(container.viewers().len(), 1);
    assert_eq!(player.inventory().held_item().item_count, 3);
    assert_eq!(player.inventory().get_stack(off_hand).item_count, 3);
    assert!(world.entities.load().is_empty());
    Ok(())
}

struct CancelInteract(AtomicBool);

impl EventRwHandler<PlayerInteractEvent> for CancelInteract {
    fn handle<'a>(
        &'a self,
        _: &'a Arc<Server>,
        event: &'a mut PlayerInteractEvent,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move { event.cancelled = self.0.load(Ordering::Relaxed) })
    }
}

struct CancelPlace(AtomicBool, AtomicUsize);

impl EventRwHandler<BlockPlaceEvent> for CancelPlace {
    fn handle<'a>(
        &'a self,
        _: &'a Arc<Server>,
        event: &'a mut BlockPlaceEvent,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            self.1.fetch_add(1, Ordering::Relaxed);
            event.cancelled = self.0.load(Ordering::Relaxed);
        })
    }
}

struct SwitchWorld(AtomicBool, Arc<World>);

impl EventRwHandler<BlockPlaceEvent> for SwitchWorld {
    fn handle<'a>(
        &'a self,
        _: &'a Arc<Server>,
        event: &'a mut BlockPlaceEvent,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if self.0.load(Ordering::Relaxed) {
                event.cancelled = true;
                event
                    .player
                    .living_entity
                    .entity
                    .world
                    .store(self.1.clone());
            }
        })
    }
}

fn start_offhand_brushing(
    server: &Arc<Server>,
    player: &Arc<Player>,
    pos: BlockPos,
) -> Result<ItemStack, Box<dyn std::error::Error>> {
    use puffkin_nbt::compound::NbtCompound;

    let world = player.world();
    world
        .level
        .loaded_chunks
        .insert(pos.chunk_position(), ChunkData::empty_sync(0, 0));
    world.set_block_state(
        &pos.down(),
        Block::STONE.default_state.id,
        BlockFlags::NOTIFY_ALL,
    );
    world.set_block_state(
        &pos,
        Block::SUSPICIOUS_SAND.default_state.id,
        BlockFlags::NOTIFY_ALL,
    );
    let mut tag = NbtCompound::new();
    tag.put_string("LootTable", "minecraft:archaeology/desert_pyramid".into());
    tag.put_int("LootTableSeed", 1);
    assert_eq!(world.load_block_entity_nbt(pos, &tag), Some(true));
    player.set_client_loaded(true);
    player.permission_lvl.store(PermissionLvl::Four);
    player
        .advancements
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .set_player(player);
    player.teleport(Vector3::new(8.5, 64.0, 11.5), None, None, player.world());
    player.get_entity().set_rotation(180.0, 0.0);
    let brush = ItemStack::new(1, &Item::BRUSH);
    player
        .inventory
        .set_stack_in_hand(Hand::Left, brush.clone());
    let packet = SUseItemOn {
        hand: VarInt(1),
        position: pos,
        face: VarInt(BlockDirection::South.to_index().into()),
        cursor_pos: Vector3::new(0.5, 0.5, 1.0),
        inside_block: false,
        is_against_world_border: false,
        sequence: VarInt(1),
    };
    player
        .client
        .java()
        .ok_or("missing client")?
        .handle_use_item_on(player, &packet, server)?;
    assert_eq!(
        player.living_entity.item_use_time.load(Ordering::Relaxed),
        200
    );
    Ok(brush)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn spectator_switch_stops_brushing() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&puffkin_data::dimension::Dimension::OVERWORLD);
    let (player, _peer) = test_support::java_sound_recipient(&server, &world, "Spectator")?;
    let pos = BlockPos::new(8, 65, 8);
    start_offhand_brushing(&server, &player, pos)?;
    assert!(player.set_gamemode(GameMode::Spectator));
    assert_eq!(
        player.living_entity.item_use_time.load(Ordering::Relaxed),
        0
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn brush_offhand_excavates_seeded_loot_on_tenth_stroke()
-> Result<(), Box<dyn std::error::Error>> {
    use puffkin_data::block_properties::SuspiciousSandLikeProperties;
    use puffkin_nbt::compound::NbtCompound;

    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&puffkin_data::dimension::Dimension::OVERWORLD);
    let (player, _peer) = test_support::java_sound_recipient(&server, &world, "Excavator")?;
    let pos = BlockPos::new(8, 65, 8);
    let brush = start_offhand_brushing(&server, &player, pos)?;
    let tick = |time| {
        world
            .level_time
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .load_from(0, i64::from(time));
        server
            .item_registry
            .on_use_tick(&brush, player.as_ref(), 201 - time);
    };
    let stage =
        || SuspiciousSandLikeProperties::from_state_id(world.get_block_state_id(&pos)).dusted;
    tick(4);
    assert_eq!(stage(), 0);
    for (time, expected) in [
        (5, 1),
        (15, 1),
        (25, 2),
        (35, 2),
        (45, 2),
        (55, 3),
        (65, 3),
        (75, 3),
        (85, 3),
    ] {
        tick(time);
        assert_eq!(stage(), expected, "tick {time}");
    }
    assert!(
        player
            .advancements
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .progress
            .map
            .get(puffkin_data::advancement::Advancement::ADVENTURE_SALVAGE_SHERD)
            .is_some_and(|progress| progress
                .get_completed_criteria()
                .any(|key| &*key == "desert_pyramid"))
    );
    let entity = world.get_block_entity(&pos).ok_or("missing brushable")?;
    let update = entity.chunk_data_nbt().ok_or("missing update")?;
    assert_eq!(update.get_byte("hit_direction"), Some(3));
    assert_eq!(
        update
            .get_compound("item")
            .and_then(|item| item.get_string("id")),
        Some("minecraft:tnt")
    );
    let mut save = NbtCompound::new();
    entity.write_nbt(&mut save);
    assert!(save.get("LootTable").is_none());
    assert!(save.get_compound("item").is_some());
    assert_eq!(
        player.inventory.get_stack_in_hand(Hand::Left).get_damage(),
        0
    );
    tick(95);
    assert_eq!(world.get_block(&pos).id, Block::SAND.id);
    assert_eq!(
        player.inventory.get_stack_in_hand(Hand::Left).get_damage(),
        1
    );
    let drops = world.get_nearby_entities(pos.to_centered_f64(), 2.0);
    assert_eq!(drops.len(), 1);
    let drop = drops.values().next().ok_or("missing drop")?;
    assert_eq!(drop.get_entity().pos.load(), Vector3::new(8.5, 65.625, 9.5));
    assert_eq!(drop.get_entity().velocity.load(), Vector3::default());
    player.get_entity().set_rotation(0.0, 0.0);
    tick(96);
    assert_eq!(
        player.living_entity.item_use_time.load(Ordering::Relaxed),
        0
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancelled_placement_resends_clicked_and_neighbour_block()
-> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&puffkin_data::dimension::Dimension::OVERWORLD);
    let (player, peer) = test_support::java_sound_recipient(&server, &world, "Builder")?;
    let cancel_interact = Arc::new(CancelInteract(AtomicBool::new(false)));
    let cancel_place = Arc::new(CancelPlace(AtomicBool::new(false), AtomicUsize::new(0)));
    server
        .plugin_manager
        .register_blocking(cancel_interact.clone(), EventPriority::Normal, None);
    server
        .plugin_manager
        .register_blocking(cancel_place.clone(), EventPriority::Normal, None);

    let switch_world = Arc::new(SwitchWorld(
        AtomicBool::new(false),
        server.create_world(
            "other-world".into(),
            puffkin_data::dimension::Dimension::THE_NETHER.clone(),
        ),
    ));
    server
        .plugin_manager
        .register_blocking(switch_world.clone(), EventPriority::Normal, None);

    let clicked = BlockPos::new(8, 63, 8);
    let neighbour = BlockPos::new(8, 64, 8);
    world
        .level
        .loaded_chunks
        .insert(clicked.chunk_position(), ChunkData::empty_sync(0, 0));
    world.set_block_state(
        &clicked,
        Block::STONE.default_state.id,
        BlockFlags::NOTIFY_ALL,
    );
    player.set_client_loaded(true);
    player.permission_lvl.store(PermissionLvl::Four);
    player
        .inventory()
        .set_stack(0, ItemStack::new(8, &Item::STONE));
    player.teleport(Vector3::new(8.5, 65.0, 9.5), None, None, player.world());

    let client = player.client.java().ok_or("missing Java client")?;
    let mut decoder = TCPNetworkDecoder::new(tokio::io::BufReader::new(peer));
    let packet = SUseItemOn {
        hand: VarInt(0),
        position: clicked,
        face: VarInt(BlockDirection::Up.to_index().into()),
        cursor_pos: Vector3::new(0.5, 1.0, 0.5),
        inside_block: false,
        is_against_world_border: false,
        sequence: VarInt(1),
    };

    for (marker, cancel, switches_world) in [
        (1, &cancel_interact.0, false),
        (2, &cancel_place.0, false),
        (3, &switch_world.0, true),
    ] {
        cancel.store(true, Ordering::Relaxed);
        // drop what the setup sent so only the answer to the click is read
        assert!(client.try_send_packet(&CKeepAlive::new(marker)));
        test_support::read_java_packets_through_marker(&mut decoder, CURRENT_MC_VERSION, marker)
            .await?;

        client.handle_use_item_on(&player, &packet, &server)?;

        assert!(client.try_send_packet(&CKeepAlive::new(marker + 10)));
        let packets = test_support::read_java_packets_through_marker(
            &mut decoder,
            CURRENT_MC_VERSION,
            marker + 10,
        )
        .await?;
        assert!(
            packets.iter().any(|p| p.id == SET_PLAYER_INVENTORY.0),
            "used stack not resent after cancel {marker}"
        );
        let resent: Vec<BlockPos> = packets
            .iter()
            .filter(|p| p.id == BLOCK_UPDATE.0)
            .map(|p| p.payload.as_ref().get_block_pos(&CURRENT_MC_VERSION))
            .collect::<Result<_, _>>()?;
        if switches_world {
            assert!(
                resent.is_empty(),
                "blocks of another world resent: {resent:?}"
            );
            player.living_entity.entity.world.store(world.clone());
        } else {
            assert!(
                resent.contains(&clicked),
                "clicked block not resent: {resent:?}"
            );
            assert!(
                resent.contains(&neighbour),
                "neighbour not resent after cancel {marker}: {resent:?}"
            );
        }
        cancel.store(false, Ordering::Relaxed);
    }
    assert_eq!(cancel_place.1.load(Ordering::Relaxed), 2);
    assert_eq!(world.get_block(&neighbour), &Block::AIR);
    server.shutdown().await;
    Ok(())
}
