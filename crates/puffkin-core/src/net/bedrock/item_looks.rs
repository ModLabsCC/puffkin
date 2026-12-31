//! Shows a Bedrock player the items in the inventory and in containers, as plugins want them to
//! look.

use std::sync::Arc;

use bytes::Bytes;
use puffkin_data::item_stack::ItemStack;
use puffkin_protocol::{
    BClientPacket,
    bedrock::{
        client::{inventory_content::CInventoryContent, inventory_slot::CInventorySlot},
        network_item::{ContainerName, FullContainerName, NetworkItemStackDescriptor},
    },
    codec::var_uint::VarUInt,
    packet::Packet,
};
use tracing::error;

use super::{
    BedrockClient, OutgoingPacket, custom_items::KnownItems, placeholders::rewritten,
    scope_packet_writer, split_raw_packet,
};
use crate::{entity::player::Player, net::item_looks::ItemLooks};

/// The number of the container that is the player's main inventory.
const MAIN_INVENTORY: u32 = 0;
const CURSOR: u32 = 59;

/// The stack behind a slot in a packet.
pub(super) struct Shown {
    stack: ItemStack,
    is_button: bool,
}

impl BedrockClient {
    /// Shows all stacks of a container. Plugins only change those that are no button in one of
    /// their menus.
    pub(crate) fn show_container<'a>(
        &self,
        container_id: u32,
        container_name: ContainerName,
        stacks: impl IntoIterator<Item = &'a ItemStack>,
        is_button: impl Fn(usize) -> bool,
    ) {
        let known_items = self.known_items();
        let has_looks = self.has_item_looks();
        let mut shown = Vec::new();
        let slots = stacks.into_iter().enumerate().map(|(slot, stack)| {
            if has_looks {
                shown.push(Shown {
                    stack: stack.clone(),
                    is_button: is_button(slot),
                });
            }
            known_items.stack(stack)
        });
        let packet = CInventoryContent {
            container_id: VarUInt(container_id),
            slots: slots.collect(),
            full_container_name: FullContainerName {
                container_name,
                dynamic_id: None,
            },
            storage_item: NetworkItemStackDescriptor::default(),
        };
        self.queue_items(&packet, shown);
    }

    /// Shows one stack of a container, see [`Self::show_container`].
    pub(crate) fn show_slot(
        &self,
        container_id: u32,
        container_name: ContainerName,
        slot: u32,
        stack: &ItemStack,
        is_button: bool,
    ) {
        let shown = self.has_item_looks().then(|| Shown {
            stack: stack.clone(),
            is_button,
        });
        let packet = CInventorySlot {
            container_id: VarUInt(container_id),
            slot: VarUInt(slot),
            full_container_name: Some(FullContainerName {
                container_name,
                dynamic_id: None,
            }),
            storage_item: None,
            item: self.known_items().stack(stack),
        };
        self.queue_items(&packet, Vec::from_iter(shown));
    }

    pub(crate) fn show_main_inventory(&self, player: &Player) {
        let stacks = player.inventory.main_inventory.read();
        let stacks = stacks.unwrap_or_else(std::sync::PoisonError::into_inner);
        self.show_container(
            MAIN_INVENTORY,
            ContainerName::Inventory,
            stacks.iter(),
            |_| false,
        );
    }

    pub(crate) fn show_cursor(&self, stack: &ItemStack) {
        self.show_container(CURSOR, ContainerName::Cursor, [stack], |_| false);
    }

    fn has_item_looks(&self) -> bool {
        let player = self.player.load();
        let server = Option::as_ref(&player).and_then(|player| player.world().server.upgrade());
        server.is_some_and(|server| server.plugin_manager.has_item_looks())
            && self.is_current_protocol()
    }

    fn queue_items<P: BClientPacket>(&self, packet: &P, shown: Vec<Shown>) {
        let data = match self.serialize_packet(packet) {
            Ok(data) => data,
            Err(err) => {
                error!("Failed to serialize Bedrock packet: {err}");
                return;
            }
        };
        if shown.is_empty() {
            self.try_enqueue_packet(data);
            return;
        }
        let (data, extras) = self.translate_outgoing(data, true);
        if let Some(data) = data
            && let Some(len) = self.reserve_bytes(data.len())
        {
            let mut packet = OutgoingPacket::normal(data, self.sub_client_id, self.id);
            packet.items = shown;
            self.queue_outgoing(packet, len);
        }
        self.queue_extra_packets(extras);
    }
}

/// The packet `data` with its items as they look to the player.
pub(super) async fn dress(
    connection: &Arc<BedrockClient>,
    packet: &OutgoingPacket,
    data: Bytes,
) -> Bytes {
    if packet.items.is_empty() {
        return data;
    }
    let Some(client) = connection.with_id(packet.sender_client_id) else {
        return data;
    };
    let player = client.player.load_full();
    let Some(player) = Option::as_ref(&player) else {
        return data;
    };
    let Some(server) = player.world().server.upgrade() else {
        return data;
    };
    if !server.plugin_manager.has_item_looks() {
        return data;
    }
    let looks = &player.item_looks;
    let mut unknown = Vec::new();
    for item in &packet.items {
        looks.want(&item.stack, item.is_button, &mut unknown);
    }
    if !unknown.is_empty() {
        // Plugins that send something to this client can't wait for their own answer.
        let _callback = client.writer_callback.lock().await;
        let asked = looks.ask(&server, player, unknown);
        scope_packet_writer(client.writer_id, asked).await;
    }
    let dressed = dress_slots(&data, &packet.items, looks, client.known_items());
    dressed.unwrap_or(data)
}

/// None if every item stays as it is.
fn dress_slots(
    data: &Bytes,
    items: &[Shown],
    looks: &ItemLooks,
    known_items: KnownItems,
) -> Option<Bytes> {
    let dress = |slot: &mut NetworkItemStackDescriptor, item: &Shown| {
        let Some(dressed) = looks.with_look(&item.stack, item.is_button) else {
            return false;
        };
        // A plugin may have put another item into the packet.
        let own = known_items.stack(&item.stack);
        if (slot.id, &slot.extra_data) != (own.id, &own.extra_data) {
            return false;
        }
        *slot = NetworkItemStackDescriptor {
            net_id: slot.net_id,
            ..known_items.stack(&dressed)
        };
        true
    };
    let (id, payload) = split_raw_packet(data)?;
    match id.into() {
        CInventoryContent::PACKET_ID => rewritten::<CInventoryContent>(&payload, |packet| {
            let mut is_changed = false;
            for (slot, item) in packet.slots.iter_mut().zip(items) {
                is_changed |= dress(slot, item);
            }
            is_changed
        }),
        CInventorySlot::PACKET_ID => rewritten::<CInventorySlot>(&payload, |packet| {
            items
                .first()
                .is_some_and(|item| dress(&mut packet.item, item))
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::marker::PhantomData;

    use puffkin_data::{dimension::Dimension, item::Item};
    use puffkin_protocol::serial::PacketRead;
    use puffkin_util::{
        GameMode,
        text::{
            TextComponent,
            color::{Color, NamedColor},
        },
    };

    use super::*;
    use crate::{
        net::{ClientPlatform, GameProfile, PlayerConfig},
        plugin::{
            BoxFuture, DynEventHandler, EventPriority, EventRwHandler, Payload,
            TypedEventRwHandler,
            item_looks::{ItemLookHandler, ItemLookRequest},
        },
        server::Server,
        test_support::{bedrock_client, server},
    };

    type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

    struct Look;

    impl EventRwHandler<ItemLookRequest> for Look {
        fn handle<'a>(
            &'a self,
            _server: &'a Arc<Server>,
            request: &'a mut ItemLookRequest,
        ) -> BoxFuture<'a, ()> {
            request.look.lore.push(TextComponent::text("Costs 5"));
            request.look.name_color = Some(Color::Named(NamedColor::Gold));
            Box::pin(async {})
        }
    }

    async fn viewer(server: &Arc<Server>, language: &str) -> TestResult<Arc<BedrockClient>> {
        let client = bedrock_client(server).await?;
        let profile = GameProfile {
            id: uuid::Uuid::new_v4(),
            name: "Viewer".into(),
            properties: arc_swap::ArcSwap::default(),
            profile_actions: None,
        };
        let config = PlayerConfig {
            locale: language.into(),
            ..PlayerConfig::default()
        };
        client.set_player(Arc::new(Player::new(
            Arc::new(ClientPlatform::Bedrock(client.clone())),
            profile,
            config,
            &server.get_world_from_dimension(&Dimension::OVERWORLD),
            GameMode::Survival,
        )));
        Ok(client)
    }

    /// The texts of the items in the next packet, as the client gets it.
    async fn texts(client: &Arc<BedrockClient>) -> TestResult<Vec<Vec<String>>> {
        let mut queue = client.outgoing_packet_queue_recv.lock().await;
        let packet = queue.as_mut().ok_or("the queue is taken")?.try_recv()?;
        let data = dress(client, &packet, packet.data.clone()).await;
        let (id, payload) = split_raw_packet(&data).ok_or("no packet")?;
        let mut slots = if i32::from(id) == CInventorySlot::PACKET_ID {
            vec![CInventorySlot::read(&mut payload.as_ref())?.item]
        } else {
            CInventoryContent::read(&mut payload.as_ref())?.slots
        };
        let texts = slots.iter_mut().map(|slot| {
            let mut texts = Vec::new();
            slot.change_texts(&mut |text| {
                texts.push(text.to_owned());
                None
            });
            texts.sort_unstable();
            texts
        });
        Ok(texts.collect())
    }

    #[tokio::test]
    async fn bedrock_players_see_the_looks_of_plugins() -> TestResult {
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let handler = TypedEventRwHandler {
            handler: Arc::new(Look),
            priority: EventPriority::Normal,
            source: None,
            _phantom: PhantomData,
        };
        let handler: Arc<dyn DynEventHandler> = Arc::new(ItemLookHandler::new(handler, false));
        let event = ItemLookRequest::get_name_static();
        server.plugin_manager.register_dyn(event, &handler);

        let logs = [3, 5].map(|count| ItemStack::new(count, &Item::OAK_LOG));
        let line = "§r§7Costs 5".to_owned();
        // The server knows the names of the game only in English.
        for (language, look) in [
            ("en_US", vec!["§r§6Oak Log".to_owned(), line.clone()]),
            ("de_DE", vec![line]),
        ] {
            let client = viewer(&server, language).await?;
            client.show_slot(1, ContainerName::Barrel, 0, &logs[0], false);
            assert_eq!(texts(&client).await?, std::slice::from_ref(&look));
            client.show_container(1, ContainerName::LevelEntity, &logs, |slot| slot == 0);
            assert_eq!(texts(&client).await?, [vec![], look]);
        }

        // Another plugin put an item of its own into the packet.
        let client = viewer(&server, "en_US").await?;
        client.show_slot(1, ContainerName::Barrel, 0, &logs[0], false);
        let mut queue = client.outgoing_packet_queue_recv.lock().await;
        let packet = queue.as_mut().ok_or("the queue is taken")?.try_recv()?;
        let other = CInventorySlot {
            container_id: VarUInt(1),
            slot: VarUInt(0),
            full_container_name: None,
            storage_item: None,
            item: client.known_items().stack(&ItemStack::new(1, &Item::STONE)),
        };
        let other = client.serialize_packet(&other)?;
        assert_eq!(dress(&client, &packet, other.clone()).await, other);
        drop(queue);
        server.shutdown().await;
        Ok(())
    }
}
