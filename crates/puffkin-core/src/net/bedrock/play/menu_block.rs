//! Blocks for screens that have none, such as the menus of plugins and chest minecarts.
//!
//! The client shows a screen only at a block that fits it. So it gets one above its player, which
//! nobody else sees. Geyser does the same in `BlockInventoryHolder`.

use puffkin_data::{
    Block, BlockState,
    screen::WindowType,
    tag::{Block as BlockTag, Taggable},
};
use puffkin_protocol::bedrock::{
    client::{CBlockActorData, CUpdateBlock},
    network_stack_latency::NetworkStackLatency,
};

#[allow(clippy::wildcard_imports)]
use super::*;
use crate::{
    block::entities::{bedrock::BedrockBlockActorBuilder, state_actor::build_state_actor},
    world::World,
};

/// The ID of a closed screen if the client refused to open it.
const REFUSED: u8 = 0xff;
/// The screen opens after this many ticks even if the client does not answer.
const MAX_WAIT: u8 = 20;
/// A screen that the client refused opens again after this many ticks.
const RETRY_DELAY: u8 = 3;
const MAX_TRIES: u8 = 7;

/// What the client has to know before its screens open.
#[derive(Default)]
pub struct Menus {
    /// The client did not confirm yet that it closed the last screen.
    is_closing: bool,
    block: Option<MenuBlock>,
}

struct MenuBlock {
    container_id: u8,
    container_type: u8,
    position: BlockPos,
    /// The other half of a double chest.
    second: Option<BlockPos>,
    tries: u8,
    phase: Phase,
}

enum Phase {
    /// The client gets some time after it refused the screen.
    Paused {
        ticks_left: u8,
    },
    /// The client answers the probe once it knows the block.
    Preparing {
        probe: Option<u64>,
        ticks_left: u8,
    },
    Open,
}

/// The block for a screen and the name of its block actor. The missing ones open for entities or work
/// only at their real block.
const fn block_for(screen: WindowType) -> Option<(&'static Block, Option<&'static str>)> {
    Some(match screen {
        WindowType::Generic9x1
        | WindowType::Generic9x2
        | WindowType::Generic9x3
        | WindowType::Generic9x4
        | WindowType::Generic9x5
        | WindowType::Generic9x6 => (&Block::CHEST, Some("Chest")),
        WindowType::Generic3x3 => (&Block::DISPENSER, Some("Dispenser")),
        WindowType::Crafter3x3 => (&Block::CRAFTER, Some("Crafter")),
        WindowType::Hopper => (&Block::HOPPER, Some("Hopper")),
        WindowType::ShulkerBox => (&Block::SHULKER_BOX, Some("ShulkerBox")),
        WindowType::Furnace => (&Block::FURNACE, Some("Furnace")),
        WindowType::BlastFurnace => (&Block::BLAST_FURNACE, Some("BlastFurnace")),
        WindowType::Smoker => (&Block::SMOKER, Some("Smoker")),
        WindowType::BrewingStand => (&Block::BREWING_STAND, Some("BrewingStand")),
        WindowType::Enchantment => (&Block::ENCHANTING_TABLE, Some("EnchantTable")),
        WindowType::Crafting => (&Block::CRAFTING_TABLE, None),
        WindowType::Anvil => (&Block::ANVIL, None),
        WindowType::Grindstone => (&Block::GRINDSTONE, None),
        WindowType::Loom => (&Block::LOOM, None),
        WindowType::Stonecutter => (&Block::STONECUTTER, None),
        WindowType::CartographyTable => (&Block::CARTOGRAPHY_TABLE, None),
        WindowType::Smithing => (&Block::SMITHING_TABLE, None),
        WindowType::Beacon | WindowType::Lectern | WindowType::Jukebox | WindowType::Merchant => {
            return None;
        }
    })
}

/// Whether the client shows this screen at the block itself.
fn shows_at(screen: WindowType, block: &'static Block) -> bool {
    match screen {
        WindowType::Generic9x3 | WindowType::Generic9x6 => {
            block.has_tag(&BlockTag::C_CHESTS)
                || block.has_tag(&BlockTag::MINECRAFT_COPPER_CHESTS)
                || block.has_tag(&BlockTag::C_BARRELS)
        }
        WindowType::Generic3x3 => block == &Block::DISPENSER || block == &Block::DROPPER,
        WindowType::ShulkerBox => block.has_tag(&BlockTag::MINECRAFT_SHULKER_BOXES),
        WindowType::Anvil => block.has_tag(&BlockTag::MINECRAFT_ANVIL),
        _ => block_for(screen).is_none_or(|(own, _)| own == block),
    }
}

const fn is_double_chest(screen: WindowType) -> bool {
    matches!(
        screen,
        WindowType::Generic9x4 | WindowType::Generic9x5 | WindowType::Generic9x6
    )
}

/// Above the head, or below the feet at the top of the world.
fn find_position(player: &Player, world: &World) -> BlockPos {
    let feet = player.get_entity().block_pos.load();
    let (bottom, top) = (world.get_bottom_y(), world.get_top_y());
    let above = feet.0.y + 2;
    let y = if above > top {
        (feet.0.y - 2).min(top)
    } else {
        above.max(bottom)
    };
    BlockPos::new(feet.0.x, y, feet.0.z)
}

impl BedrockClient {
    fn menus(&self) -> std::sync::MutexGuard<'_, Menus> {
        self.menus
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Opens the screen at this block, or at one of its own if the block does not fit.
    pub(crate) fn open_screen(
        &self,
        player: &Player,
        screen: WindowType,
        packet: &CContainerOpen,
        block: Option<&'static Block>,
        title: &TextComponent,
    ) {
        // An added block that looks like none of the game isn't one either
        let known_blocks = self.known_blocks();
        let block = block.filter(|block| !known_blocks.shows(block.default_state.id));
        let own = block_for(screen).filter(|_| !block.is_some_and(|block| shows_at(screen, block)));
        let Some((block, actor)) = own else {
            self.try_enqueue_client_packet(packet);
            return;
        };
        self.remove_menu_block(player);
        let position = find_position(player, &player.world());
        let second = is_double_chest(screen).then(|| position.east());
        let title = title.0.to_bedrock_legacy(player.locale());
        let state = BlockState::to_be_network_id(block.default_state.id);
        for at in std::iter::once(position).chain(second) {
            self.try_enqueue_client_packet(&CUpdateBlock::new(at, state));
            let Some(actor) = actor else { continue };
            let mut data = BedrockBlockActorBuilder::new(actor, at).custom_name(Some(&title));
            if let Some(second) = second {
                let leads = at == second;
                let other = if leads { position } else { second };
                data = data
                    .put_int("pairx", other.0.x)
                    .put_int("pairz", other.0.z)
                    .put_bool("pairlead", leads);
            }
            if screen == WindowType::ShulkerBox {
                data = data.put_byte("facing", BlockDirection::Up as i8);
            }
            self.try_enqueue_client_packet(&CBlockActorData::new(at, data.finish()));
        }
        self.menus().block = Some(MenuBlock {
            container_id: packet.container_id,
            container_type: packet.container_type,
            position,
            second,
            tries: 1,
            phase: self.prepare_menu(),
        });
    }

    fn prepare_menu(&self) -> Phase {
        let probe = self.next_latency_id.fetch_add(1, Ordering::Relaxed);
        self.try_enqueue_client_packet(&NetworkStackLatency {
            timestamp: probe,
            from_server: true,
        });
        Phase::Preparing {
            probe: Some(probe),
            ticks_left: MAX_WAIT,
        }
    }

    /// Whether the client does not know this screen yet. It gets everything in it once it is open.
    pub(crate) fn is_preparing_menu(&self, container_id: u32) -> bool {
        self.menus().block.as_ref().is_some_and(|block| {
            u32::from(block.container_id) == container_id && !matches!(block.phase, Phase::Open)
        })
    }

    /// Closes a screen for the client, which confirms it.
    pub(crate) fn close_screen(&self, container_id: u8, container_type: u8) {
        if self.is_preparing_menu(u32::from(container_id)) {
            return;
        }
        // The own inventory is always there, whether the client shows it or not.
        self.menus().is_closing |= container_id != 0;
        self.try_enqueue_client_packet(&SContainerClose {
            container_id,
            container_type,
            server_initiated_close: true,
        });
    }

    /// Shows the client again what is really there.
    pub(crate) fn remove_menu_block(&self, player: &Player) {
        let Some(block) = self.menus().block.take() else {
            return;
        };
        let world = player.world();
        for position in std::iter::once(block.position).chain(block.second) {
            let state = world.get_block_state_id(&position);
            let known_blocks = self.known_blocks();
            self.try_enqueue_client_packet(&CUpdateBlock::new(
                position,
                known_blocks.network_id(state),
            ));
            if known_blocks.shows(state) {
                continue;
            }
            let actor = build_state_actor(position, state).or_else(|| {
                let block_entity = world.get_block_entity(&position)?;
                block_entity.bedrock_block_actor_data(state)
            });
            if let Some(actor) = actor {
                self.try_enqueue_client_packet(&CBlockActorData::new(position, actor));
            }
        }
    }

    pub fn tick_menu(&self, player: &Player) {
        {
            let mut menus = self.menus();
            let Some(block) = &mut menus.block else {
                return;
            };
            match &mut block.phase {
                Phase::Paused { ticks_left: 0 } => block.phase = self.prepare_menu(),
                Phase::Paused { ticks_left } => *ticks_left -= 1,
                Phase::Preparing { ticks_left, .. } => *ticks_left = ticks_left.saturating_sub(1),
                Phase::Open => return,
            }
        }
        self.open_prepared_menu(player);
    }

    /// Returns whether the client answered the probe for a menu.
    pub(super) fn is_menu_probe(&self, player: &Player, answered: u64) -> bool {
        let is_for_menu = match &mut self.menus().block {
            Some(MenuBlock {
                phase: Phase::Preparing { probe, .. },
                ..
            }) => probe.take_if(|probe| *probe == answered).is_some(),
            _ => false,
        };
        if is_for_menu {
            self.open_prepared_menu(player);
        }
        is_for_menu
    }

    /// Takes note that the client closed a screen. Returns whether it refused a menu that will open
    /// again.
    pub(super) fn confirm_close(&self, player: &Player, container_id: u8) -> bool {
        let is_refused = {
            let mut menus = self.menus();
            menus.is_closing = false;
            match &mut menus.block {
                Some(block) if container_id == REFUSED => {
                    if matches!(block.phase, Phase::Open) {
                        if block.tries == MAX_TRIES {
                            return false;
                        }
                        block.tries += 1;
                        block.phase = Phase::Paused {
                            ticks_left: RETRY_DELAY,
                        };
                    }
                    true
                }
                _ => false,
            }
        };
        self.open_prepared_menu(player);
        is_refused
    }

    fn open_prepared_menu(&self, player: &Player) {
        let mut menus = self.menus();
        let is_closing = menus.is_closing;
        let Some(block) = &mut menus.block else {
            return;
        };
        let Phase::Preparing { probe, ticks_left } = &block.phase else {
            return;
        };
        if *ticks_left > 0 && (probe.is_some() || is_closing) {
            return;
        }
        block.phase = Phase::Open;
        self.try_enqueue_client_packet(&CContainerOpen {
            container_id: block.container_id,
            container_type: block.container_type,
            position: block.position,
            target_entity_id: VarLong(-1),
        });
        menus.is_closing = false;
        // Sending what is in it asks for the phase.
        drop(menus);
        let screen_handler = player
            .current_screen_handler
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        screen_handler
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .sync_state();
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use bytes::Bytes;
    use puffkin_data::{
        custom_block::{self, Definition, Pictures},
        data_component_impl::{CustomNameImpl, LoreImpl},
        dimension::Dimension,
        item::Item,
    };
    use puffkin_inventory::{SimpleInventory, anvil::AnvilScreenHandler};
    use puffkin_protocol::{
        Packet,
        bedrock::{
            client::{
                inventory_content::CInventoryContent, inventory_slot::CInventorySlot,
                item_stack_response::CItemStackResponse,
            },
            server::item_stack_request::{
                ItemStackRequest, ItemStackRequestAction, ItemStackRequestSlotInfo,
                SItemStackRequest,
            },
        },
        serial::PacketRead,
    };
    use puffkin_util::{
        math::vector3::Vector3,
        translation::{Locale, add_translation},
    };

    use super::*;
    use crate::{
        net::{ClientPlatform, GameProfile, PlayerConfig, bedrock::built_in_pack::built_in_pack},
        plugin::{
            BoxFuture, EventRwHandler,
            api::{
                events::{EventPriority, player::player_drop_item::PlayerDropItemEvent},
                gui::{PluginGui, PluginInventory, PluginScreenHandler},
            },
        },
        test_support::{bedrock_client, bedrock_packets, server},
    };

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    const BLOCK: i32 = CUpdateBlock::PACKET_ID;
    const ACTOR: i32 = CBlockActorData::PACKET_ID;
    const PROBE: i32 = NetworkStackLatency::PACKET_ID;
    const OPEN: i32 = CContainerOpen::PACKET_ID;
    const CLOSE: i32 = SContainerClose::PACKET_ID;
    const CONTENT: i32 = CInventoryContent::PACKET_ID;
    /// Above the head of the player.
    const ABOVE: BlockPos = BlockPos::new(8, 66, 8);

    struct Viewer {
        client: Arc<BedrockClient>,
        player: Arc<Player>,
    }

    impl Viewer {
        async fn new(server: &Arc<Server>) -> Result<Self, Box<dyn std::error::Error>> {
            Self::with_language(server, "en_US").await
        }

        async fn with_language(
            server: &Arc<Server>,
            language: &str,
        ) -> Result<Self, Box<dyn std::error::Error>> {
            let client = bedrock_client(server).await?;
            let profile = GameProfile {
                id: uuid::Uuid::new_v4(),
                name: "Viewer".into(),
                properties: arc_swap::ArcSwap::default(),
                profile_actions: None,
            };
            let player = Arc::new(Player::new(
                Arc::new(ClientPlatform::Bedrock(client.clone())),
                profile,
                PlayerConfig {
                    locale: language.into(),
                    ..PlayerConfig::default()
                },
                &server.get_world_from_dimension(&Dimension::OVERWORLD),
                GameMode::Survival,
            ));
            (player.get_entity()).set_pos(Vector3::new(8.5, 64.0, 8.5));
            let sync = &player.screen_handler_sync_handler;
            sync.store_player(player.clone());
            client.set_player(player.clone());
            Ok(Self { client, player })
        }

        fn open(&self, id: u8, window_type: WindowType) -> Arc<PluginInventory> {
            let size = PluginGui::inventory_size(window_type);
            let inventory = Arc::new(PluginInventory::new(size));
            let gui = PluginGui {
                window_type,
                title: TextComponent::text("Shop"),
                inventory: inventory.clone(),
                allow_grab_items: true,
                allow_put_items: true,
                free_slots: Vec::new(),
                owner: None,
            };
            let menu = PluginScreenHandler::new(id, self.player.inventory(), &gui);
            let menu = Arc::new(std::sync::Mutex::new(menu));
            (self.player).open_handled_screen_direct(menu, &gui.title);
            inventory
        }

        /// The packets about menus since the last call.
        async fn sent(&self) -> Vec<(i32, Bytes)> {
            let mut sent = Vec::new();
            for packet in bedrock_packets(&self.client).await {
                let mut payload = packet.as_ref();
                let id = VarUInt::read(&mut payload).expect("a packet has an ID").0 as i32;
                let payload = packet.slice_ref(payload);
                let is_sent = match id {
                    CONTENT => (1..59).contains(&payload[0]),
                    id => [BLOCK, ACTOR, PROBE, OPEN, CLOSE].contains(&id),
                };
                if is_sent {
                    sent.push((id, payload));
                }
            }
            sent
        }

        fn answer(&self, probe: &(i32, Bytes)) {
            let probe = read(probe);
            (self.client).handle_network_stack_latency(&self.player, probe);
        }

        fn close(&self, container_id: u8) {
            let packet = SContainerClose {
                container_id,
                container_type: 0,
                server_initiated_close: false,
            };
            self.client.handle_container_close(&self.player, &packet);
        }
    }

    fn read<P: Packet + PacketRead>((id, payload): &(i32, Bytes)) -> P {
        assert_eq!(*id, P::PACKET_ID);
        P::read(&mut payload.as_ref()).expect("the packet can be read")
    }

    fn ids(packets: &[(i32, Bytes)]) -> Vec<i32> {
        packets.iter().map(|(id, _)| *id).collect()
    }

    #[tokio::test]
    async fn a_menu_opens_once_the_client_knows_its_block() -> TestResult {
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let viewer = Viewer::new(&server).await?;

        viewer.open(1, WindowType::Generic9x1);
        let sent = viewer.sent().await;
        assert_eq!(ids(&sent), [BLOCK, ACTOR, PROBE]);
        let block: CUpdateBlock = read(&sent[0]);
        assert_eq!(block.block_position, ABOVE);
        let chest = BlockState::to_be_network_id(Block::CHEST.default_state.id);
        assert_eq!(block.block_runtime_id.0, chest);
        viewer.client.tick_menu(&viewer.player);
        assert!(viewer.sent().await.is_empty());

        viewer.answer(&sent[2]);
        let sent = viewer.sent().await;
        assert_eq!(ids(&sent), [OPEN, CONTENT]);
        let open: CContainerOpen = read(&sent[0]);
        assert_eq!((open.container_id, open.position), (1, ABOVE));
        let content: CInventoryContent = read(&sent[1]);
        // A chest has three rows. The other two can't be used.
        assert_eq!(content.slots.len(), 27);
        assert!(content.slots[8].id == 0 && content.slots[9].id != 0);

        viewer.close(1);
        assert!(!viewer.player.has_open_container());
        let sent = viewer.sent().await;
        assert_eq!(ids(&sent), [BLOCK, CLOSE]);
        let block: CUpdateBlock = read(&sent[0]);
        let air = BlockState::to_be_network_id(Block::AIR.default_state.id);
        assert_eq!(
            (block.block_position, block.block_runtime_id.0),
            (ABOVE, air)
        );
        server.shutdown().await;
        Ok(())
    }

    /// To the client, an added chest is no chest when it has its own look.
    #[tokio::test]
    async fn an_added_chest_opens_at_a_chest_of_the_game() -> TestResult {
        let pictures = Pictures {
            files: [("menu:safe".into(), b"png"[..].into())].into(),
            sides: std::array::from_fn(|_| Some("menu:safe".into())),
            variants: Vec::new(),
        };
        let definition = Definition {
            pictures: Some(pictures),
            ..Definition::of(&Block::CHEST)
        };
        let safe = custom_block::add("menu:safe", &Item::CHEST, definition)?;
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let (knows_it, was_there_before) =
            (Viewer::new(&server).await?, Viewer::new(&server).await?);
        knows_it.client.built_in_pack.store(built_in_pack());
        let packet = CContainerOpen {
            container_id: 1,
            container_type: 0,
            position: BlockPos::ZERO,
            target_entity_id: VarLong(-1),
        };
        for (viewer, expected) in [
            (knows_it, &[BLOCK, ACTOR, PROBE][..]),
            (was_there_before, &[OPEN]),
        ] {
            let (screen, title) = (WindowType::Generic9x3, TextComponent::text("Safe"));
            (viewer.client).open_screen(&viewer.player, screen, &packet, Some(safe), &title);
            assert_eq!(ids(&viewer.sent().await), expected);
        }
        server.shutdown().await;
        Ok(())
    }

    #[tokio::test]
    async fn a_menu_waits_until_the_last_one_is_closed() -> TestResult {
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let viewer = Viewer::new(&server).await?;
        viewer.open(1, WindowType::Hopper);
        viewer.answer(&viewer.sent().await[2]);
        assert_eq!(ids(&viewer.sent().await), [OPEN, CONTENT]);

        viewer.open(2, WindowType::Generic9x6);
        let sent = viewer.sent().await;
        // The double chest has two halves.
        let expected = [CLOSE, BLOCK, BLOCK, ACTOR, BLOCK, ACTOR, PROBE];
        assert_eq!(ids(&sent), expected);
        let second: CUpdateBlock = read(&sent[4]);
        assert_eq!(second.block_position, ABOVE.east());
        viewer.answer(&sent[6]);
        assert!(viewer.sent().await.is_empty());

        viewer.close(1);
        assert_eq!(viewer.player.screen_id(), 2);
        assert_eq!(ids(&viewer.sent().await), [OPEN, CONTENT, CLOSE]);
        server.shutdown().await;
        Ok(())
    }

    #[tokio::test]
    async fn a_refused_menu_is_tried_again_but_not_forever() -> TestResult {
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let viewer = Viewer::new(&server).await?;
        viewer.open(1, WindowType::Furnace);
        for attempt in 1..=MAX_TRIES {
            // The client does not answer either.
            for _ in 0..=RETRY_DELAY + MAX_WAIT {
                viewer.client.tick_menu(&viewer.player);
            }
            let sent = ids(&viewer.sent().await);
            assert!(sent.contains(&OPEN), "attempt {attempt}: {sent:?}");
            assert!(viewer.player.has_open_container());
            viewer.close(REFUSED);
        }
        assert!(!viewer.player.has_open_container());
        server.shutdown().await;
        Ok(())
    }

    /// Bedrock clients can't translate the texts of items themselves, and the anvil gets the name
    /// back that they show.
    #[tokio::test]
    async fn players_see_items_in_their_language() -> TestResult {
        let languages = [
            ("en_US", Locale::EnUs, ["Ticket", "§r§7Seat 5"]),
            ("de_DE", Locale::DeDe, ["Fahrkarte", "§r§7Platz 5"]),
        ];
        for (_, locale, [name, _]) in languages {
            add_translation("menu_block", "ticket", name, locale);
        }
        add_translation("menu_block", "seat", "Seat %s", Locale::EnUs);
        add_translation("menu_block", "seat", "Platz %s", Locale::DeDe);
        let mut ticket = ItemStack::new(1, &Item::PAPER);
        ticket.set_data_component(CustomNameImpl {
            name: TextComponent::translate("menu_block:ticket", []),
        });
        ticket.set_data_component(LoreImpl {
            lines: vec![TextComponent::translate(
                "menu_block:seat",
                [TextComponent::text("5")],
            )],
        });

        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let mut viewers = Vec::new();
        for (language, _, texts) in languages {
            let viewer = Viewer::with_language(&server, language).await?;
            viewer.player.inventory().set_stack(0, ticket.clone());
            viewers.push((viewer, texts));
        }
        let texts_of = |packet: &(i32, Bytes)| {
            let mut content: CInventoryContent = read(packet);
            let mut texts = HashSet::new();
            content.slots[0].change_texts(&mut |text| {
                texts.insert(text.to_owned());
                None
            });
            texts
        };
        for (viewer, texts) in &viewers {
            let expected = HashSet::from(texts.map(str::to_owned));
            let own = &viewer.player.player_screen_handler;
            viewer.player.on_screen_handler_opened(own);
            let sent = bedrock_packets(&viewer.client).await;
            let mut payload = sent.first().ok_or("no inventory")?.as_ref();
            let id = VarUInt::read(&mut payload)?.0 as i32;
            let own = (id, Bytes::copy_from_slice(payload));
            assert_eq!(texts_of(&own), expected);

            viewer
                .open(1, WindowType::Generic9x1)
                .set_stack(0, ticket.clone());
            viewer.answer(&viewer.sent().await[2]);
            let sent = viewer.sent().await;
            assert_eq!(ids(&sent), [OPEN, CONTENT]);
            assert_eq!(texts_of(&sent[1]), expected);

            let slots = Arc::new(SimpleInventory::new(3));
            slots.set_stack(0, ticket.clone());
            let anvil = AnvilScreenHandler::new(2, viewer.player.inventory(), slots);
            *(viewer.player.current_screen_handler.lock()).map_err(|_| "poisoned")? =
                Arc::new(std::sync::Mutex::new(anvil));
            let unchanged = viewer.player.typed_item_name(texts[0]);
            assert_eq!(unchanged, ticket.get_hover_name());
            assert_eq!(viewer.player.typed_item_name("Mine"), "Mine");
        }
        server.shutdown().await;
        Ok(())
    }

    #[tokio::test]
    async fn slots_that_a_menu_does_not_have_take_no_items() -> TestResult {
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let viewer = Viewer::new(&server).await?;
        let menu = viewer.open(1, WindowType::Generic9x1);
        let own = viewer.player.inventory();
        own.set_stack(0, ItemStack::new(5, &Item::DIAMOND));
        let slot = |container_name, slot_id| ItemStackRequestSlotInfo {
            container_name: FullContainerName {
                container_name,
                dynamic_id: None,
            },
            slot_id,
            stack_id: 0,
        };
        let place = |slot_id| SItemStackRequest {
            requests: vec![ItemStackRequest {
                request_id: VarInt(1),
                actions: vec![ItemStackRequestAction::Place {
                    count: 5,
                    source: slot(ContainerName::HotBar, 0),
                    destination: slot(ContainerName::LevelEntity, slot_id),
                }],
                filter_strings: Vec::new(),
                filter_cause: 0,
            }],
        };
        (viewer.client).handle_item_stack_request(&viewer.player, place(9));
        assert_eq!(own.get_stack(0).item_count, 5);
        (viewer.client).handle_item_stack_request(&viewer.player, place(8));
        assert_eq!(own.get_stack(0).item_count, 0);
        assert_eq!(menu.get_stack(8).item_count, 5);
        server.shutdown().await;
        Ok(())
    }

    struct RefusesDrops;

    impl EventRwHandler<PlayerDropItemEvent> for RefusesDrops {
        fn handle<'a>(
            &'a self,
            _server: &'a Arc<Server>,
            event: &'a mut PlayerDropItemEvent,
        ) -> BoxFuture<'a, ()> {
            event.cancelled = true;
            Box::pin(std::future::ready(()))
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn refused_drops_come_back() -> TestResult {
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let viewer = Viewer::new(&server).await?;
        viewer.player.world().add_player(&viewer.player)?;
        let plugin = Arc::new(RefusesDrops);
        (server.plugin_manager).register_blocking(plugin, EventPriority::Normal, None);
        let own = viewer.player.inventory();
        own.set_stack(0, ItemStack::new(5, &Item::DIAMOND));
        (viewer.player).on_screen_handler_opened(&viewer.player.player_screen_handler);
        bedrock_packets(&viewer.client).await;

        let drop = SItemStackRequest {
            requests: vec![ItemStackRequest {
                request_id: VarInt(1),
                actions: vec![ItemStackRequestAction::Drop {
                    count: 2,
                    source: ItemStackRequestSlotInfo {
                        container_name: FullContainerName {
                            container_name: ContainerName::HotBar,
                            dynamic_id: None,
                        },
                        slot_id: 0,
                        stack_id: 0,
                    },
                    randomly: false,
                }],
                filter_strings: Vec::new(),
                filter_cause: 0,
            }],
        };
        (viewer.client).handle_item_stack_request(&viewer.player, drop);

        assert_eq!(own.get_stack(0).item_count, 5);
        // The response says that they are gone, so the slot has to come after it.
        let packets = bedrock_packets(&viewer.client).await;
        let ids = packets.iter().map(|packet| {
            let mut payload = packet.as_ref();
            VarUInt::read(&mut payload).expect("a packet has an ID").0 as i32
        });
        let ids: Vec<_> = ids
            .filter(|id| [CItemStackResponse::PACKET_ID, CInventorySlot::PACKET_ID].contains(id))
            .collect();
        assert_eq!(
            ids,
            [CItemStackResponse::PACKET_ID, CInventorySlot::PACKET_ID]
        );
        server.shutdown().await;
        Ok(())
    }
}
