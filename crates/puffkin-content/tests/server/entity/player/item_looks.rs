use crate::test_support::{self, java_sound_recipient};
use puffkin_core::{
    entity::{EntityBase, player::Player},
    plugin::{
        BoxFuture, DynEventHandler, EventPriority, EventRwHandler, Payload, TypedEventRwHandler,
        api::gui::{PluginGui, PluginInventory, PluginScreenHandler},
        item_looks::{ItemLookHandler, ItemLookRequest},
    },
    server::Server,
};
use puffkin_data::{
    custom_item,
    data_component_impl::{BundleContentsImpl, ItemNameImpl, LoreImpl},
    dimension::Dimension,
    item::Item,
    item_stack::ItemStack,
    packet::{CURRENT_MC_VERSION, clientbound::play},
    screen::WindowType,
};
use puffkin_inventory::{
    Inventory, SimpleInventory, merchant::merchant_screen_handler::MerchantScreenHandler,
    screen_handler::SharedScreenHandler, stonecutter_screen_handler::StonecutterScreenHandler,
};
use puffkin_protocol::{
    RawPacket, ServerPacket,
    codec::{
        item_stack_seralizer::{ItemStackSerializer, OptionalItemStackHash},
        var_int::VarInt,
    },
    java::{
        client::play::{CKeepAlive, CMerchantOffers, MerchantOffer},
        packet_decoder::TCPNetworkDecoder,
        server::play::{SClickSlot, SRecipeBookChangeSettings, SSetCreativeSlot, SlotActionType},
    },
    ser::{NetworkReadExt, NetworkWriteExt},
};
use puffkin_util::{
    GameMode,
    math::position::BlockPos,
    text::{
        TextComponent,
        color::{Color, NamedColor},
        hover::HoverEvent,
    },
};
use puffkin_world::chunk::ChunkData;
use std::{
    collections::HashMap,
    marker::PhantomData,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU32, Ordering},
    },
};
use tokio::io::{BufReader, DuplexStream};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const CURSOR: (i32, i16) = (-1, -1);
/// The window with the player's own inventory.
const OWN: i32 = 0;
const FIRST_HOTBAR_SLOT: i16 = 36;

/// Writes a price on every item.
struct Prices {
    price: AtomicU32,
    asked: Mutex<Vec<&'static str>>,
}

impl EventRwHandler<ItemLookRequest> for Prices {
    fn handle<'a>(
        &'a self,
        _server: &'a Arc<Server>,
        request: &'a mut ItemLookRequest,
    ) -> BoxFuture<'a, ()> {
        let item = request.item.item.registry_key;
        assert_eq!(request.item.item_count, 1);
        let mut asked = self.asked.lock().unwrap_or_else(PoisonError::into_inner);
        asked.push(item);
        drop(asked);
        let price = self.price.load(Ordering::Relaxed);
        let line = format!("{item} costs {price} for %player_name%");
        request.look.lore.push(TextComponent::text(line));
        request.look.name_color = Some(Color::Named(NamedColor::Gold));
        Box::pin(std::future::ready(()))
    }
}

impl Prices {
    fn install(server: &Server, wants_buttons: bool) -> Arc<Self> {
        let prices = Arc::new(Self {
            price: AtomicU32::new(5),
            asked: Mutex::default(),
        });
        let handler = TypedEventRwHandler {
            handler: prices.clone(),
            priority: EventPriority::Normal,
            source: Some("prices".into()),
            _phantom: PhantomData,
        };
        let handler: Arc<dyn DynEventHandler> =
            Arc::new(ItemLookHandler::new(handler, wants_buttons));
        let event = ItemLookRequest::get_name_static();
        server.plugin_manager.register_dyn(event, &handler);
        prices
    }

    /// The items that it was asked for since the last call.
    fn asked(&self) -> Vec<&'static str> {
        let mut asked = self.asked.lock().unwrap_or_else(PoisonError::into_inner);
        let mut asked = std::mem::take(&mut *asked);
        asked.sort_unstable();
        asked
    }
}

/// A client that knows what it shows.
struct Client {
    server: Arc<Server>,
    player: Arc<Player>,
    decoder: TCPNetworkDecoder<BufReader<DuplexStream>>,
    marker: i64,
    /// The revision of the last slots that it got.
    revision: VarInt,
    shown: HashMap<(i32, i16), ItemStack>,
    /// The slots of the last packets.
    told: Vec<(i32, i16)>,
}

impl Client {
    fn new(server: &Arc<Server>) -> TestResult<Self> {
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let pos = BlockPos::new(8, 64, 8);
        let chunks = &world.level.loaded_chunks;
        chunks.insert(pos.chunk_position(), ChunkData::empty_sync(0, 0));
        let (player, peer) = java_sound_recipient(server, &world, "Alex")?;
        player.get_entity().set_pos(pos.to_f64());
        let sync = &player.screen_handler_sync_handler;
        sync.store_player(player.clone());
        Ok(Self {
            server: server.clone(),
            player,
            decoder: TCPNetworkDecoder::new(BufReader::new(peer)),
            marker: 0,
            revision: VarInt(0),
            shown: HashMap::new(),
            told: Vec::new(),
        })
    }

    fn join(&self) {
        let own = &self.player.player_screen_handler;
        self.player.on_screen_handler_opened(own);
    }

    /// Takes over what the server sent, and returns all of it.
    async fn read(&mut self) -> TestResult<Vec<RawPacket>> {
        self.marker += 1;
        let client = self.player.client.java().ok_or("missing Java client")?;
        assert!(client.try_send_packet(&CKeepAlive::new(self.marker)));
        let packets = test_support::read_java_packets_through_marker(
            &mut self.decoder,
            CURRENT_MC_VERSION,
            self.marker,
        )
        .await?;
        self.told.clear();
        for packet in &packets {
            let mut read = &packet.payload[..];
            let mut slots = Vec::new();
            if packet.id == play::CONTAINER_SET_CONTENT.0 {
                let window = read.get_var_int()?.0;
                self.revision = read.get_var_int()?;
                for slot in 0..read.get_var_int()?.0 {
                    slots.push(((window, slot as i16), item(&mut read)?));
                }
                slots.push((CURSOR, item(&mut read)?));
            } else if packet.id == play::CONTAINER_SET_SLOT.0 {
                let window = read.get_var_int()?.0;
                self.revision = read.get_var_int()?;
                slots.push(((window, read.get_i16_be()?), item(&mut read)?));
            } else if packet.id == play::SET_CURSOR_ITEM.0 {
                slots.push((CURSOR, item(&mut read)?));
            }
            self.told.extend(slots.iter().map(|(slot, _)| *slot));
            self.shown.extend(slots);
        }
        Ok(packets)
    }

    async fn tick(&mut self) -> TestResult<Vec<RawPacket>> {
        self.player.tick();
        self.read().await
    }

    fn lines(&self, slot: (i32, i16)) -> Vec<String> {
        lines(&self.shown[&slot])
    }

    /// Clicks like the real client, which already shows what comes of it.
    fn click(
        &mut self,
        slot: i16,
        button: i8,
        mode: SlotActionType,
        after: &[(i16, u8)],
        cursor: u8,
    ) {
        let screen = screen(&self.player);
        let screen = screen.lock().unwrap_or_else(PoisonError::into_inner);
        let window = i32::from(screen.sync_id());
        drop(screen);
        let kind = [(window, slot), CURSOR]
            .iter()
            .map(|slot| &self.shown[slot])
            .find(|stack| !stack.is_empty())
            .cloned()
            .unwrap_or_else(|| ItemStack::EMPTY.clone());
        let mut array_of_changed_slots = Vec::new();
        for &(slot, count) in after {
            let stack = kind.copy_with_count(count);
            array_of_changed_slots.push((slot, hash(&stack)));
            self.shown.insert((window, slot), stack);
        }
        let carried = kind.copy_with_count(cursor);
        let carried_item = hash(&carried);
        self.shown.insert(CURSOR, carried);
        let packet = SClickSlot {
            sync_id: VarInt(window),
            revision: self.revision,
            slot,
            button,
            mode,
            length_of_array: VarInt(after.len() as i32),
            array_of_changed_slots,
            carried_item,
        };
        self.player.on_slot_click(packet, &self.server);
    }

    fn next_window(&self) -> u8 {
        self.player.increment_screen_handler_sync_id();
        self.player.screen_handler_sync_id.load(Ordering::Relaxed)
    }

    /// Opens a chest or a menu of a plugin.
    fn open(&self, stacks: &[ItemStack], free_slots: Vec<usize>) -> i32 {
        let inventory = Arc::new(PluginInventory::new(9));
        for (slot, stack) in stacks.iter().enumerate() {
            inventory.set_stack(slot, stack.clone());
        }
        let gui = PluginGui {
            window_type: WindowType::Generic9x1,
            title: TextComponent::text("Shop"),
            inventory,
            allow_grab_items: false,
            allow_put_items: false,
            free_slots,
            owner: None,
        };
        let window = self.next_window();
        let menu = PluginScreenHandler::new(window, self.player.inventory(), &gui);
        let menu = Arc::new(Mutex::new(menu));
        self.player.open_handled_screen_direct(menu, &gui.title);
        window.into()
    }
}

fn screen(player: &Player) -> SharedScreenHandler {
    let screen = player.current_screen_handler.lock();
    screen.unwrap_or_else(PoisonError::into_inner).clone()
}

fn put_on_cursor(player: &Player, stack: ItemStack) {
    let screen = screen(player);
    let screen = screen.lock().unwrap_or_else(PoisonError::into_inner);
    let cursor = screen.get_behaviour().cursor_stack.lock();
    *cursor.unwrap_or_else(PoisonError::into_inner) = stack;
}

fn item(read: &mut &[u8]) -> TestResult<ItemStack> {
    Ok(ItemStackSerializer::read(read)?.to_stack())
}

fn lines(stack: &ItemStack) -> Vec<String> {
    let lore = stack.get_data_component::<LoreImpl>();
    let lines = lore.map_or(&[][..], |lore| &lore.lines);
    lines.iter().map(|line| line.clone().get_text()).collect()
}

/// What the client sends for a stack that it shows.
fn hash(stack: &ItemStack) -> OptionalItemStackHash {
    let mut bytes = Vec::new();
    bytes.write_bool(!stack.is_empty()).unwrap();
    if !stack.is_empty() {
        let mut number = |number: usize| bytes.write_var_int(&VarInt(number as i32)).unwrap();
        number(stack.item.id.into());
        number(stack.item_count.into());
        let (added, removed): (Vec<_>, Vec<_>) =
            stack.patch.iter().partition(|(_, value)| value.is_some());
        number(added.len());
        for (id, value) in added {
            bytes.write_var_int(&VarInt(id.to_id().into())).unwrap();
            let value = value.as_ref().map(|value| value.get_hash());
            bytes.write_i32_be(value.unwrap_or_default()).unwrap();
        }
        bytes.write_var_int(&VarInt(removed.len() as i32)).unwrap();
        for (id, _) in removed {
            bytes.write_var_int(&VarInt(id.to_id().into())).unwrap();
        }
    }
    OptionalItemStackHash::read(&mut bytes.as_slice()).unwrap()
}

fn has(packet: &RawPacket, text: &str) -> bool {
    let mut parts = packet.payload.windows(text.len());
    parts.any(|part| part == text.as_bytes())
}

fn find(packets: &[RawPacket], id: puffkin_data::packet::PacketId) -> Vec<&RawPacket> {
    packets.iter().filter(|packet| packet.id == id.0).collect()
}

fn log(count: u8) -> ItemStack {
    ItemStack::new(count, &Item::OAK_LOG)
}

fn logs_cost(price: u32) -> Vec<String> {
    vec![format!("oak_log costs {price} for Alex")]
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn items_look_different_and_stay_the_same() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let prices = Prices::install(&server, false);
    let mut client = Client::new(&server)?;
    let own = client.player.inventory().clone();
    // One that somebody chopped, and one from a shop.
    own.set_stack(0, log(3));
    own.set_stack(1, log(5));
    let mut sword = ItemStack::new(1, &Item::DIAMOND_SWORD);
    sword.set_data_component(LoreImpl {
        lines: vec![TextComponent::text("Sharp")],
    });
    own.set_stack(2, sword.clone());
    let bundle = BundleContentsImpl::new(vec![log(2)]);
    let mut bag = ItemStack::new(1, &Item::BUNDLE);
    bag.set_data_component(bundle);
    own.set_stack(3, bag.clone());

    client.join();
    client.read().await?;
    let slot = |slot: i16| (OWN, FIRST_HOTBAR_SLOT + slot);
    assert_eq!(client.lines(slot(0)), logs_cost(5));
    let chopped = client.shown[&slot(0)].copy_with_count(5);
    assert!(chopped.are_equal(&client.shown[&slot(1)]));
    let name = chopped.get_data_component::<ItemNameImpl>();
    let color = name.and_then(|name| name.text().0.style.color);
    assert_eq!(color, Some(Color::Named(NamedColor::Gold)));
    let of_sword = client.lines(slot(2));
    assert_eq!(of_sword, ["Sharp", "diamond_sword costs 5 for Alex"]);
    let in_bag = client.shown[&slot(3)].get_data_component::<BundleContentsImpl>();
    let in_bag = &in_bag.ok_or("the bundle is empty")?.items[0];
    assert_eq!(lines(in_bag), logs_cost(5));
    assert_eq!(prices.asked(), ["bundle", "diamond_sword", "oak_log"]);

    // The items themselves have none of it, and neither has what comes back from the client.
    for (index, stack) in [log(3), log(5), sword, bag].into_iter().enumerate() {
        assert!(own.get_stack(index).are_equal(&stack));
        let from_client = client.shown[&slot(index as i16)].clone().from_client();
        assert!(from_client.are_equal(&stack), "slot {index}");
    }
    server.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn clicks_do_not_bring_items_back() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    Prices::install(&server, false);
    // Its custom data has more than one entry for the client.
    let ruby = custom_item::add("looks:ruby", &Item::EMERALD, Vec::new(), None)?;
    for item in [&Item::OAK_LOG, ruby] {
        clicks_do_not_bring_back(item, &server).await?;
    }
    server.shutdown().await;
    Ok(())
}

async fn clicks_do_not_bring_back(item: &'static Item, server: &Arc<Server>) -> TestResult {
    let mut client = Client::new(server)?;
    let own = client.player.inventory().clone();
    own.set_stack(0, ItemStack::new(8, item));
    client.join();
    client.read().await?;
    let look = client.lines((OWN, FIRST_HOTBAR_SLOT));
    assert_eq!(look.len(), 1);

    let (a, b) = (FIRST_HOTBAR_SLOT, FIRST_HOTBAR_SLOT + 1);
    // The slot, the button, and how many are there and on the cursor afterwards: half of the stack,
    // one of them, the rest, everything, and into another slot.
    for (slot, button, left, cursor) in [
        (a, 1, 4, 4),
        (b, 1, 1, 3),
        (b, 0, 4, 0),
        (a, 0, 0, 4),
        (b, 0, 8, 0),
    ] {
        let after = &[(slot, left)];
        client.click(slot, button, SlotActionType::Pickup, after, cursor);
        client.tick().await?;
        let name = item.registry_key;
        assert_eq!(client.told, [], "after a click on {slot} with {name}");
    }
    client.click(b, 0, SlotActionType::QuickMove, &[(b, 0), (9, 8)], 0);
    client.tick().await?;
    assert_eq!(client.told, []);
    assert!(own.get_stack(9).are_equal(&ItemStack::new(8, item)));

    // A client that is wrong still gets the item, and it has its look.
    client.click(9, 0, SlotActionType::Pickup, &[(9, 3)], 5);
    client.tick().await?;
    assert_eq!(client.told, [(OWN, 9), CURSOR]);
    assert_eq!(client.lines(CURSOR), look);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_click_that_crosses_the_cursor_leaves_no_ghost() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let prices = Prices::install(&server, false);
    let mut client = Client::new(&server)?;
    client.player.inventory().set_stack(0, log(8));
    client.join();
    client.read().await?;
    let slot = FIRST_HOTBAR_SLOT;
    client.click(slot, 0, SlotActionType::Pickup, &[(slot, 0)], 8);
    client.tick().await?;

    // The stack on the cursor is on its way again while the client puts it down.
    prices.price.store(6, Ordering::Relaxed);
    client.player.refresh_item_looks();
    client.player.tick();
    client.click(slot, 0, SlotActionType::Pickup, &[(slot, 8)], 0);
    client.read().await?;
    client.tick().await?;
    assert_eq!(client.shown[&CURSOR].item_count, 0);
    assert_eq!(client.shown[&(OWN, slot)].item_count, 8);
    server.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refresh_reaches_everything_on_the_screen() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let mut client = Client::new(&server)?;
    let own = client.player.inventory().clone();
    own.set_stack(0, log(3));
    client.join();
    client.read().await?;
    let hotbar = (OWN, FIRST_HOTBAR_SLOT);
    assert_eq!(client.lines(hotbar), [""; 0]);

    // A plugin that comes later is asked right away.
    let prices = Prices::install(&server, true);
    client.tick().await?;
    assert_eq!(client.lines(hotbar), logs_cost(5));

    let window = client.open(&[log(1)], vec![0]);
    put_on_cursor(&client.player, log(7));
    client.tick().await?;
    client.tick().await?;
    assert_eq!(client.told, []);
    prices.asked();

    prices.price.store(6, Ordering::Relaxed);
    client.player.refresh_item_looks();
    client.tick().await?;
    // The hotbar comes after the nine slots of the menu and 27 of the main inventory.
    for slot in [(window, 0), (window, FIRST_HOTBAR_SLOT), CURSOR] {
        assert_eq!(client.lines(slot), logs_cost(6), "{slot:?}");
    }
    assert_eq!(prices.asked(), ["oak_log"]);
    client.tick().await?;
    assert_eq!(client.told, []);

    server.plugin_manager.unregister_handlers("prices");
    client.tick().await?;
    assert!(client.shown[&(window, 0)].are_equal(&log(1)));
    assert!(client.shown[&CURSOR].are_equal(&log(7)));
    server.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn buttons_keep_their_look() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    Prices::install(&server, false);
    let mut client = Client::new(&server)?;
    client.player.inventory().set_stack(0, log(3));
    client.join();
    let window = client.open(&[log(1), log(1)], vec![1]);
    client.read().await?;
    assert_eq!(client.lines((window, 0)), [""; 0]);
    assert_eq!(client.lines((window, 1)), logs_cost(5));
    assert_eq!(client.lines((window, FIRST_HOTBAR_SLOT)), logs_cost(5));

    // The next window with the same number is a chest.
    Prices::install(&server, true);
    client.tick().await?;
    assert_eq!(client.lines((window, 0)), logs_cost(5));
    server.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn creative_players_leave_nothing_behind() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    Prices::install(&server, false);
    let mut client = Client::new(&server)?;
    client.player.gamemode.store(GameMode::Creative);
    client.join();
    client.read().await?;

    let slot = FIRST_HOTBAR_SLOT;
    let own = client.player.inventory().clone();
    let put = |client: &Client, stack: &ItemStack| {
        let packet = SSetCreativeSlot {
            slot,
            clicked_item: ItemStackSerializer::from(stack.clone()),
        };
        let java = client.player.client.java().unwrap();
        java.handle_set_creative_slot(&client.player, packet)
            .unwrap();
    };
    // From a tab of the client, where it looks like in the original game.
    put(&client, &log(1));
    client.tick().await?;
    assert_eq!(client.told, [(OWN, slot)]);
    assert_eq!(client.lines((OWN, slot)), logs_cost(5));

    // The client puts back what it got, with everything that is written on it.
    let shown = client.shown[&(OWN, slot)].copy_with_count(4);
    put(&client, &shown);
    client.tick().await?;
    assert_eq!(client.told, []);
    assert!(own.get_stack(0).are_equal(&log(4)));
    server.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn trades_and_messages_show_the_look() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let prices = Prices::install(&server, false);
    let mut client = Client::new(&server)?;
    client.join();
    client.read().await?;

    let cost = ItemStackSerializer::from(ItemStack::new(3, &Item::EMERALD));
    let offer = MerchantOffer {
        base_cost_a: cost.clone(),
        output: ItemStackSerializer::from(log(16)),
        cost_b: None,
        reward_exp: true,
        uses: 0,
        max_uses: 12,
        xp: 2,
        special_price: 0,
        price_multiplier: 0.05,
        demand: 0,
    };
    let offers = vec![offer];
    let own = client.player.inventory();
    let inventory = Arc::new(SimpleInventory::new(3));
    let window = client.next_window();
    let trades = MerchantScreenHandler::new(window, own, inventory, offers.clone());
    let title = TextComponent::text("Trader");
    let player = &client.player;
    player.open_handled_screen_direct(Arc::new(Mutex::new(trades)), &title);
    let offers = CMerchantOffers::new(
        VarInt(window.into()),
        offers,
        VarInt(2),
        VarInt(9),
        true,
        true,
    );
    player.try_send_client_packet(&offers);
    for price in [5, 6] {
        let packets = client.read().await?;
        let trade = find(&packets, play::MERCHANT_OFFERS);
        assert_eq!(trade.len(), 1);
        let trade = CMerchantOffers::read(&mut &trade[0].payload[..], &CURRENT_MC_VERSION)?;
        assert_eq!(lines(&trade.offers[0].output.0), logs_cost(price));
        assert_eq!(trade.offers[0].output.0.item_count, 16);
        assert_eq!((trade.villager_level.0, trade.experience.0), (2, 9));
        assert_eq!(prices.asked(), ["oak_log"]);
        prices.price.store(6, Ordering::Relaxed);
        client.player.refresh_item_looks();
        client.player.tick();
    }
    client.read().await?;

    let shown = HoverEvent::ShowItem {
        id: "minecraft:oak_log".into(),
        count: Some(2),
        components: None,
    };
    let text = TextComponent::text("Oak Log").hover_event(shown);
    let text = TextComponent::translate("commands.give.success.single", [text]);
    client.player.send_system_message(&text);
    let packets = client.read().await?;
    let message = find(&packets, play::SYSTEM_CHAT);
    assert!(has(message[0], "oak_log costs 6 for "));
    assert!(!has(message[0], "%player_name%"));
    server.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn recipes_get_their_look_once_the_player_sees_them() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let prices = Prices::install(&server, false);
    let mut client = Client::new(&server)?;
    client.join();
    client.read().await?;
    assert_eq!(prices.asked(), [""; 0]);

    let turn_book = |client: &Client, is_open| {
        let settings = SRecipeBookChangeSettings {
            book_type: VarInt(0),
            is_open,
            is_filtering: false,
        };
        let java = client.player.client.java().unwrap();
        java.handle_recipe_book_change_settings(&server, &client.player, &settings);
    };
    turn_book(&client, true);
    let packets = client.read().await?;
    let recipes = find(&packets, play::RECIPE_BOOK_ADD);
    assert_eq!(recipes.len(), 1);
    assert!(has(recipes[0], "oak_planks costs 5 for "));
    assert!(!has(recipes[0], "%player_name%"));
    assert!(prices.asked().len() > 500);
    turn_book(&client, false);
    turn_book(&client, true);
    let packets = client.read().await?;
    assert!(find(&packets, play::RECIPE_BOOK_ADD).is_empty());

    let own = client.player.inventory();
    let cutter = StonecutterScreenHandler::new(client.next_window(), own, None);
    let title = TextComponent::text("Cutter");
    let player = &client.player;
    player.open_handled_screen_direct(Arc::new(Mutex::new(cutter)), &title);
    let packets = client.read().await?;
    assert!(has(
        find(&packets, play::UPDATE_RECIPES)[0],
        "stone_slab costs 5 for "
    ));

    // Both are on the screen.
    prices.price.store(6, Ordering::Relaxed);
    client.player.refresh_item_looks();
    let packets = client.tick().await?;
    for (id, line) in [
        (play::RECIPE_BOOK_ADD, "oak_planks costs 6 for "),
        (play::UPDATE_RECIPES, "stone_slab costs 6 for "),
    ] {
        assert!(has(find(&packets, id)[0], line), "{line}");
    }
    server.shutdown().await;
    Ok(())
}
