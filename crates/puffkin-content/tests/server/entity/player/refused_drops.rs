use super::shared_containers::ChestFactory;
use crate::test_support::{self, java_sound_recipient};
use puffkin_core::block::entities::chest::ChestBlockEntity;
use puffkin_core::block::registry::BlockActionResult;
use puffkin_core::entity::{EntityBase, player::Player};
use puffkin_core::plugin::{
    BoxFuture, EventRwHandler,
    api::events::{EventPriority, player::player_drop_item::PlayerDropItemEvent},
};
use puffkin_core::server::Server;
use puffkin_core::world::World;
use puffkin_data::data_component_impl::BundleContentsImpl;
use puffkin_data::dimension::Dimension;
use puffkin_data::entity::EntityType;
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::packet::{
    CURRENT_MC_VERSION,
    clientbound::play::{CONTAINER_SET_SLOT, SET_CURSOR_ITEM},
};
use puffkin_inventory::screen_handler::{SLOT_INDEX_OUTSIDE, SharedScreenHandler};
use puffkin_protocol::codec::{
    item_stack_seralizer::{ItemStackSerializer, OptionalItemStackHash},
    var_int::VarInt,
};
use puffkin_protocol::java::{
    client::play::CKeepAlive,
    packet_decoder::TCPNetworkDecoder,
    server::play::{SClickSlot, SSetCreativeSlot, SlotActionType},
};
use puffkin_util::{GameMode, math::position::BlockPos};
use puffkin_world::chunk::ChunkData;
use std::sync::{
    Arc, Mutex, PoisonError,
    atomic::{AtomicBool, Ordering},
};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const RESULT_SLOT: i16 = 0;
const CRAFTING_SLOT: i16 = 1;
const HEAD_SLOT: i16 = 5;
const HOTBAR_SLOT: i16 = 36;
const OUTSIDE: i16 = SLOT_INDEX_OUTSIDE as i16;

/// Hears of every drop and refuses it if it is told to.
#[derive(Default)]
struct Drops {
    refuses: AtomicBool,
    closes_screen: AtomicBool,
    found_locked_screen: AtomicBool,
    heard: Mutex<Vec<(String, u8)>>,
}

impl EventRwHandler<PlayerDropItemEvent> for Drops {
    fn handle<'a>(
        &'a self,
        _server: &'a Arc<Server>,
        event: &'a mut PlayerDropItemEvent,
    ) -> BoxFuture<'a, ()> {
        if screen(&event.player).try_lock().is_err() {
            self.found_locked_screen.store(true, Ordering::Relaxed);
        } else if self.closes_screen.load(Ordering::Relaxed) {
            event.player.close_handled_screen();
        }
        self.heard
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((event.item_name.clone(), event.count));
        event.cancelled = self.refuses.load(Ordering::Relaxed);
        Box::pin(std::future::ready(()))
    }
}

impl Drops {
    fn install(server: &Server) -> Arc<Self> {
        let plugin = Arc::new(Self::default());
        server
            .plugin_manager
            .register_blocking::<PlayerDropItemEvent, _>(
                plugin.clone(),
                EventPriority::Normal,
                None,
            );
        plugin
    }

    /// The drops since the last call.
    fn heard(&self) -> Vec<(String, u8)> {
        assert!(!self.found_locked_screen.load(Ordering::Relaxed));
        std::mem::take(&mut *self.heard.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// A player whose client hears about the inventory.
struct Client {
    player: Arc<Player>,
    decoder: TCPNetworkDecoder<tokio::io::BufReader<tokio::io::DuplexStream>>,
    marker: i64,
}

impl Client {
    fn new(server: &Arc<Server>, world: &Arc<World>, pos: BlockPos) -> TestResult<Self> {
        let (player, peer) = java_sound_recipient(server, world, "Dropper")?;
        player.get_entity().set_pos(pos.to_f64());
        let sync = &player.screen_handler_sync_handler;
        sync.store_player(player.clone());
        player.on_screen_handler_opened(&player.player_screen_handler);
        let decoder = TCPNetworkDecoder::new(tokio::io::BufReader::new(peer));
        Ok(Self {
            player,
            decoder,
            marker: 0,
        })
    }

    /// The slots with their amounts that the client was told since the last call.
    async fn told(&mut self) -> TestResult<Vec<(i16, u8)>> {
        self.marker += 1;
        let client = self.player.client.java().ok_or("missing Java client")?;
        assert!(client.try_send_packet(&CKeepAlive::new(self.marker)));
        let packets = test_support::read_java_packets_through_marker(
            &mut self.decoder,
            CURRENT_MC_VERSION,
            self.marker,
        )
        .await?;
        let told = packets.iter().filter_map(|packet| match packet.id {
            // The window and the revision come first, with one byte each.
            id if id == CONTAINER_SET_SLOT.0 => {
                let slot = i16::from_be_bytes([packet.payload[2], packet.payload[3]]);
                Some((slot, packet.payload[4]))
            }
            id if id == SET_CURSOR_ITEM.0 => Some((OUTSIDE, packet.payload[0])),
            _ => None,
        });
        Ok(told.collect())
    }
}

fn screen(player: &Player) -> SharedScreenHandler {
    let screen = player.current_screen_handler.lock();
    screen.unwrap_or_else(PoisonError::into_inner).clone()
}

fn stack_in(player: &Player, slot: i16) -> ItemStack {
    let screen = screen(player);
    let screen = screen.lock().unwrap_or_else(PoisonError::into_inner);
    if slot == OUTSIDE {
        let cursor = screen.get_behaviour().cursor_stack.lock();
        return cursor.unwrap_or_else(PoisonError::into_inner).clone();
    }
    screen.get_behaviour().slots[slot as usize].get_cloned_stack()
}

/// Puts a stack into a slot or on the cursor, and the client knows about it.
fn put(player: &Player, slot: i16, stack: ItemStack) {
    let screen = screen(player);
    let mut screen = screen.lock().unwrap_or_else(PoisonError::into_inner);
    if slot == OUTSIDE {
        let cursor = screen.get_behaviour().cursor_stack.lock();
        *cursor.unwrap_or_else(PoisonError::into_inner) = stack;
    } else {
        screen.get_behaviour().slots[slot as usize].set_stack(stack);
    }
    screen.send_content_updates();
}

/// What a client says that it shows.
fn shown(stack: &ItemStack) -> OptionalItemStackHash {
    let mut bytes = vec![u8::from(!stack.is_empty())];
    if !stack.is_empty() {
        assert!(stack.item.id < 128, "only one byte is written");
        // No components are added or removed.
        bytes.extend([stack.item.id as u8, stack.item_count, 0, 0]);
    }
    OptionalItemStackHash::read(&mut bytes.as_slice()).unwrap()
}

/// Clicks like a client, which already shows that `thrown` items are gone from the slot.
fn click(
    server: &Arc<Server>,
    player: &Arc<Player>,
    (slot, button, mode): (i16, i8, SlotActionType),
    thrown: u8,
) {
    let (sync_id, revision) = {
        let screen = screen(player);
        let screen = screen.lock().unwrap_or_else(PoisonError::into_inner);
        let revision = screen.get_behaviour().revision.load(Ordering::Relaxed);
        (screen.sync_id(), revision)
    };
    let mut rest = stack_in(player, slot);
    rest.decrement(thrown);
    let (changed, carried_item) = if slot == OUTSIDE {
        (Vec::new(), shown(&rest))
    } else {
        (vec![(slot, shown(&rest))], shown(ItemStack::EMPTY))
    };
    let packet = SClickSlot {
        sync_id: VarInt(sync_id.into()),
        revision: VarInt(revision as i32),
        slot,
        button,
        mode,
        length_of_array: VarInt(changed.len() as i32),
        array_of_changed_slots: changed,
        carried_item,
    };
    player.on_slot_click(packet, server);
}

fn items_in_world(world: &World) -> u32 {
    let entities = world.entities.load();
    entities
        .iter()
        .filter(|entity| entity.get_entity().entity_type == &EntityType::ITEM)
        .filter_map(|entity| entity.get_item_entity())
        .map(|item| {
            let stack = item.get_item_stack().lock();
            u32::from(stack.unwrap_or_else(PoisonError::into_inner).item_count)
        })
        .sum()
}

fn world_with_ground(server: &Server) -> (Arc<World>, BlockPos) {
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let pos = BlockPos::new(8, 64, 8);
    let chunks = &world.level.loaded_chunks;
    chunks.insert(pos.chunk_position(), ChunkData::empty_sync(0, 0));
    (world, pos)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_client_sees_items_again_that_it_may_not_drop() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let (world, pos) = world_with_ground(&server);
    let mut client = Client::new(&server, &world, pos)?;
    let player = client.player.clone();
    let plugin = Drops::install(&server);

    for refuses in [true, false] {
        plugin.refuses.store(refuses, Ordering::Relaxed);
        for (count, is_whole_stack) in [(10, false), (10, true), (1, false)] {
            put(&player, HOTBAR_SLOT, ItemStack::new(count, &Item::DIRT));
            client.told().await?;

            player.drop_held_item(is_whole_stack);

            let dropped = if is_whole_stack { count } else { 1 };
            assert_eq!(plugin.heard(), [("dirt".to_string(), dropped)]);
            let left = stack_in(&player, HOTBAR_SLOT).item_count;
            let told = client.told().await?;
            if refuses {
                assert_eq!(left, count);
                assert_eq!(told, [(HOTBAR_SLOT, count)]);
                assert_eq!(items_in_world(&world), 0);
            } else {
                assert_eq!(left, count - dropped);
                assert!(told.is_empty(), "the client already knows: {told:?}");
            }
        }
    }
    assert_eq!(items_in_world(&world), 1 + 10 + 1);
    server.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn refused_items_go_back_into_an_open_inventory() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let (world, pos) = world_with_ground(&server);
    let mut client = Client::new(&server, &world, pos)?;
    let player = client.player.clone();
    let plugin = Drops::install(&server);

    let (one, all) = (
        SClickSlot::BUTTON_DROP_SINGLE,
        SClickSlot::BUTTON_DROP_STACK,
    );
    let throws = [
        (HOTBAR_SLOT, one, SlotActionType::Throw, &Item::DIRT, 10, 1),
        (HOTBAR_SLOT, all, SlotActionType::Throw, &Item::DIRT, 10, 10),
        (
            HEAD_SLOT,
            one,
            SlotActionType::Throw,
            &Item::IRON_HELMET,
            1,
            1,
        ),
        (
            OUTSIDE,
            SClickSlot::BUTTON_LEFT,
            SlotActionType::Pickup,
            &Item::DIRT,
            10,
            10,
        ),
        (
            OUTSIDE,
            SClickSlot::BUTTON_RIGHT,
            SlotActionType::Pickup,
            &Item::DIRT,
            10,
            1,
        ),
    ];
    for (slot, button, mode, item, count, thrown) in throws {
        for refuses in [true, false] {
            plugin.refuses.store(refuses, Ordering::Relaxed);
            let before = items_in_world(&world);
            put(&player, slot, ItemStack::new(count, item));
            client.told().await?;

            click(&server, &player, (slot, button, mode.clone()), thrown);

            let name = item.registry_key.to_string();
            assert_eq!(plugin.heard(), [(name, thrown)]);
            let gone = if refuses { 0 } else { thrown };
            assert_eq!(stack_in(&player, slot).item_count, count - gone);
            assert_eq!(items_in_world(&world), before + u32::from(gone));
            let corrections = [(slot, count)];
            let corrections = if refuses { &corrections[..] } else { &[] };
            assert_eq!(client.told().await?, corrections);
            put(&player, slot, ItemStack::EMPTY.clone());
        }
    }
    server.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn refused_items_without_a_slot_go_into_the_inventory() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let (world, pos) = world_with_ground(&server);
    let player = Client::new(&server, &world, pos)?.player;
    let plugin = Drops::install(&server);
    plugin.refuses.store(true, Ordering::Relaxed);
    let has = |item| player.inventory().count_item(item);

    put(&player, OUTSIDE, ItemStack::new(3, &Item::OAK_LOG));
    let place = (CRAFTING_SLOT, 0, SlotActionType::Pickup);
    click(&server, &player, place, 0);
    assert_eq!(stack_in(&player, RESULT_SLOT).item_count, 4);
    let throw = |slot| (slot, SClickSlot::BUTTON_DROP_STACK, SlotActionType::Throw);
    // With the ingredient, the result comes back too.
    click(&server, &player, throw(CRAFTING_SLOT), 3);
    assert_eq!(plugin.heard(), [("oak_log".to_string(), 3)]);
    assert_eq!(stack_in(&player, CRAFTING_SLOT).item_count, 3);
    assert_eq!(stack_in(&player, RESULT_SLOT).item_count, 4);
    // Throwing the result goes on until nothing is left to craft with.
    click(&server, &player, throw(RESULT_SLOT), 0);
    assert_eq!(plugin.heard(), vec![("oak_planks".to_string(), 4); 3]);
    assert_eq!(has(&Item::OAK_PLANKS), 12);

    // What lies on the cursor would be gone with a closed screen.
    let chest = ChestFactory(Arc::new(ChestBlockEntity::new(pos)));
    player.open_handled_screen(&chest, None);
    put(&player, OUTSIDE, ItemStack::new(10, &Item::DIRT));
    plugin.closes_screen.store(true, Ordering::Relaxed);
    let outside = (OUTSIDE, SClickSlot::BUTTON_LEFT, SlotActionType::Pickup);
    click(&server, &player, outside, 10);
    plugin.closes_screen.store(false, Ordering::Relaxed);
    assert_eq!(plugin.heard(), [("dirt".to_string(), 10)]);
    assert_eq!(has(&Item::DIRT), 10);

    player.gamemode.store(GameMode::Creative);
    let client = player.client.java().ok_or("missing Java client")?;
    let stack = ItemStack::new(5, &Item::STONE);
    let packet = SSetCreativeSlot::new(-1, ItemStackSerializer::from(stack));
    client.handle_set_creative_slot(&player, packet)?;
    assert_eq!(plugin.heard(), [("stone".to_string(), 5)]);
    assert_eq!(has(&Item::STONE), 5);

    assert_eq!(items_in_world(&world), 0);
    server.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_bundle_keeps_what_may_not_be_dropped() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let (world, pos) = world_with_ground(&server);
    let player = Client::new(&server, &world, pos)?.player;
    let plugin = Drops::install(&server);

    let mut bundle = ItemStack::new(1, &Item::BUNDLE);
    let contents = BundleContentsImpl::new(vec![ItemStack::new(10, &Item::DIRT)]);
    bundle.set_data_component(contents);
    for refuses in [true, false] {
        plugin.refuses.store(refuses, Ordering::Relaxed);
        player.inventory().set_held_item(bundle.clone());
        let used = server
            .item_registry
            .on_use(&bundle, &player, puffkin_util::Hand::Right);
        assert!(matches!(used, BlockActionResult::Success));
        for _ in 0..20 {
            player.do_tick(&server);
        }
        assert_eq!(plugin.heard(), [("dirt".to_string(), 10)]);
        let held = player.inventory().held_item();
        let contents = held.get_data_component::<BundleContentsImpl>();
        let is_empty = contents.is_none_or(|contents| contents.items.is_empty());
        assert_eq!(is_empty, !refuses);
        assert_eq!(items_in_world(&world), if refuses { 0 } else { 10 });
    }
    server.shutdown().await;
    Ok(())
}
