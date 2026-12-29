//! Handlers that want only some packets. The server skips them for all others, before it builds
//! an event.

use std::sync::Arc;

use arc_swap::ArcSwapOption;

use super::{
    BoxFuture, DynEventHandler, EventPriority, Payload, PluginManager, QueuedEvent,
    server::packet::{PacketReceivedEvent, PacketSentEvent},
};
use crate::{entity::player::Player, net::ClientPlatform, server::Server};

/// Whose packet a number belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PacketEdition {
    Java,
    Bedrock,
}

/// The packets that a handler of [`PacketSentEvent`] or [`PacketReceivedEvent`] wants.
#[derive(Default)]
pub struct PacketFilter {
    java: Vec<i32>,
    bedrock: Vec<i32>,
    /// The entity IDs of the players whose packets it wants. `None` stands for all players.
    players: ArcSwapOption<Vec<i32>>,
}

impl PacketFilter {
    /// Wants the packets with these numbers, of all players.
    #[must_use]
    pub fn new(java: Vec<i32>, bedrock: Vec<i32>) -> Self {
        Self {
            java,
            bedrock,
            players: ArcSwapOption::empty(),
        }
    }

    /// Narrows the filter to these players, or opens it to all of them again.
    pub fn set_players(&self, players: Option<Vec<i32>>) {
        self.players.store(players.map(Arc::new));
    }

    /// Adds a player to those whose packets the handler wants. Changes nothing if it wants all.
    pub fn add_player(&self, player: i32) {
        self.change_players(|players| {
            if !players.contains(&player) {
                players.push(player);
            }
        });
    }

    /// Takes a player from those whose packets the handler wants.
    pub fn remove_player(&self, player: i32) {
        self.change_players(|players| players.retain(|other| *other != player));
    }

    fn change_players(&self, change: impl Fn(&mut Vec<i32>)) {
        self.players.rcu(|players| {
            players.as_ref().map(|players| {
                let mut players = Vec::clone(players);
                change(&mut players);
                Arc::new(players)
            })
        });
    }

    fn wants(&self, edition: PacketEdition, id: i32) -> bool {
        match edition {
            PacketEdition::Java => self.java.contains(&id),
            PacketEdition::Bedrock => self.bedrock.contains(&id),
        }
    }

    fn wants_of(&self, player: &Player, id: i32) -> bool {
        PacketEdition::of(player).is_some_and(|edition| self.wants(edition, id))
            && (self.players.load().as_ref())
                .is_none_or(|players| players.contains(&player.entity_id()))
    }
}

impl PacketEdition {
    /// The edition of a player, which a simulated one does not have.
    #[must_use]
    pub fn of(player: &Player) -> Option<Self> {
        match *player.client {
            ClientPlatform::Java(_) => Some(Self::Java),
            ClientPlatform::Bedrock(_) => Some(Self::Bedrock),
            ClientPlatform::SimulatedPlayer(_) => None,
        }
    }
}

/// Hands only the packets that its filter wants on to a handler.
pub struct FilteredHandler<H> {
    pub filter: Arc<PacketFilter>,
    pub handler: H,
}

impl<H: DynEventHandler> DynEventHandler for FilteredHandler<H> {
    fn handle_dyn<'a>(&'a self, server: &'a Arc<Server>, event: QueuedEvent) -> BoxFuture<'a, ()> {
        let sent = event
            .read()
            .map(|e: &PacketSentEvent| (&e.player, e.packet_id));
        let received = || {
            event
                .read()
                .map(|e: &PacketReceivedEvent| (&e.player, e.packet_id))
        };
        let packet = sent.or_else(received);
        if packet.is_some_and(|(player, id)| self.filter.wants_of(player, id)) {
            self.handler.handle_dyn(server, event)
        } else {
            Box::pin(std::future::ready(()))
        }
    }

    fn is_blocking(&self) -> bool {
        self.handler.is_blocking()
    }

    fn get_priority(&self) -> &EventPriority {
        self.handler.get_priority()
    }

    fn source(&self) -> Option<&str> {
        self.handler.source()
    }

    fn handler_id(&self) -> Option<u32> {
        self.handler.handler_id()
    }

    fn packet_filter(&self) -> Option<&Arc<PacketFilter>> {
        Some(&self.filter)
    }
}

impl PluginManager {
    /// Whether a handler of `E` wants this packet of at least one player.
    #[must_use]
    pub fn wants_packet<E: Payload + 'static>(&self, edition: PacketEdition, id: i32) -> bool {
        self.any_packet_filter::<E>(|filter| filter.wants(edition, id))
    }

    /// Whether a handler of `E` wants this packet of the player.
    #[must_use]
    pub fn wants_packet_of<E: Payload + 'static>(&self, player: &Player, id: i32) -> bool {
        self.any_packet_filter::<E>(|filter| filter.wants_of(player, id))
    }

    /// Whether handlers can run in the middle of the tick because of a packet that it sends.
    /// Those for Java packets run later, in the task that writes them.
    #[must_use]
    pub(crate) fn handles_sent_packets_in_tick(&self, players: &[Arc<Player>]) -> bool {
        let is_bedrock = |player: &Arc<Player>| player.client.bedrock().is_some();
        self.any_packet_filter::<PacketSentEvent>(|filter| {
            !filter.bedrock.is_empty() && players.iter().any(is_bedrock)
        })
    }

    /// The filter of the handler that a plugin registered with this ID.
    #[must_use]
    pub fn packet_filter(&self, source: &str, handler_id: u32) -> Option<Arc<PacketFilter>> {
        let handlers = self.handlers.load();
        let handler = [
            PacketSentEvent::get_name_static(),
            PacketReceivedEvent::get_name_static(),
        ]
        .into_iter()
        .filter_map(|event| handlers.get(event))
        .flatten()
        .find(|h| h.handler_id() == Some(handler_id) && h.source() == Some(source))?;
        handler.packet_filter().cloned()
    }

    /// Takes a player who leaves out of all filters.
    pub(crate) fn forget_packets_of(&self, player: &Player) {
        let handlers = self.handlers.load();
        for filter in (handlers.values().flatten()).filter_map(|handler| handler.packet_filter()) {
            filter.remove_player(player.entity_id());
        }
    }

    /// Whether `is_wanted` holds for one filter. A handler without a filter wants everything.
    fn any_packet_filter<E: Payload + 'static>(
        &self,
        is_wanted: impl Fn(&PacketFilter) -> bool,
    ) -> bool {
        let handlers = self.handlers.load();
        handlers.get(E::get_name_static()).is_some_and(|handlers| {
            (handlers.iter()).any(|h| h.packet_filter().is_none_or(|filter| is_wanted(filter)))
        })
    }
}

#[cfg(test)]
mod tests {
    use std::{
        error::Error,
        marker::PhantomData,
        sync::atomic::{AtomicUsize, Ordering},
    };

    use bytes::Bytes;
    use puffkin_data::packet::{CURRENT_MC_VERSION, clientbound::play::SET_CAMERA};
    use puffkin_protocol::{
        codec::var_int::VarInt,
        java::{
            client::play::{CKeepAlive, CSetCamera},
            packet_decoder::TCPNetworkDecoder,
        },
    };

    use super::*;
    use crate::{
        plugin::{EventRwHandler, TypedEventRwHandler},
        test_support::{java_sound_recipient, read_java_packets_through_marker, server},
    };

    const PLUGIN: &str = "test";
    const MARKER: i64 = 7;

    /// Lets players look through the entity 9.
    #[derive(Default)]
    struct OtherCamera(AtomicUsize);

    impl EventRwHandler<PacketSentEvent> for OtherCamera {
        fn handle<'a>(
            &'a self,
            _: &'a Arc<Server>,
            event: &'a mut PacketSentEvent,
        ) -> BoxFuture<'a, ()> {
            self.0.fetch_add(1, Ordering::Relaxed);
            event.payload = Bytes::from_static(&[9]);
            Box::pin(std::future::ready(()))
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_handler_changes_only_the_packets_it_wants() -> Result<(), Box<dyn Error>> {
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let plugins = &server.plugin_manager;
        let world = server.worlds.load()[0].clone();
        let (watched, watched_peer) = java_sound_recipient(&server, &world, "Watched")?;
        let (other, other_peer) = java_sound_recipient(&server, &world, "Other")?;

        let cameras = Arc::new(OtherCamera::default());
        let filter = Arc::new(PacketFilter::new(vec![SET_CAMERA.0], Vec::new()));
        filter.set_players(Some(vec![watched.entity_id()]));
        let handler: Arc<dyn DynEventHandler> = Arc::new(FilteredHandler {
            filter,
            handler: TypedEventRwHandler {
                handler: cameras.clone(),
                priority: EventPriority::Normal,
                source: Some(PLUGIN.to_owned()),
                _phantom: PhantomData::<PacketSentEvent>,
            },
        });
        plugins.register_dyn(PacketSentEvent::get_name_static(), &handler);
        // The writer runs handlers for Java packets, so entities still tick in parallel
        assert!(!plugins.handles_sent_packets_in_tick(&world.players.load()));

        let mut cameras_seen = Vec::new();
        for (player, peer) in [(&watched, watched_peer), (&other, other_peer)] {
            let client = player.client.java().ok_or("Expected a Java player")?;
            let mut decoder = TCPNetworkDecoder::new(tokio::io::BufReader::new(peer));
            for forget in [false, true] {
                if forget {
                    plugins.forget_packets_of(player);
                }
                client
                    .enqueue_client_packet(&CSetCamera::new(VarInt(5)))
                    .await;
                client.enqueue_client_packet(&CKeepAlive::new(MARKER)).await;
                let packets =
                    read_java_packets_through_marker(&mut decoder, CURRENT_MC_VERSION, MARKER)
                        .await?;
                let cameras = packets.iter().filter(|packet| packet.id == SET_CAMERA.0);
                cameras_seen.extend(cameras.map(|packet| packet.payload.to_vec()));
            }
        }
        assert_eq!(cameras_seen, [[9], [5], [5], [5]]);
        assert_eq!(cameras.0.load(Ordering::Relaxed), 1);

        server.shutdown().await;
        Ok(())
    }

    #[test]
    fn only_a_handler_without_a_filter_wants_everything() {
        let plugins = PluginManager::new(Vec::new());
        let wants = |edition, id| plugins.wants_packet::<PacketSentEvent>(edition, id);
        let register = |filter: Option<PacketFilter>| {
            let handler = TypedEventRwHandler {
                handler: Arc::new(OtherCamera::default()),
                priority: EventPriority::Normal,
                source: None,
                _phantom: PhantomData::<PacketSentEvent>,
            };
            let handler: Arc<dyn DynEventHandler> = match filter {
                Some(filter) => Arc::new(FilteredHandler {
                    filter: Arc::new(filter),
                    handler,
                }),
                None => Arc::new(handler),
            };
            plugins.register_dyn(PacketSentEvent::get_name_static(), &handler);
        };
        assert!(!wants(PacketEdition::Java, 1));
        register(Some(PacketFilter::new(vec![1], vec![2])));
        assert!(wants(PacketEdition::Java, 1) && wants(PacketEdition::Bedrock, 2));
        assert!(!wants(PacketEdition::Java, 2) && !wants(PacketEdition::Bedrock, 1));
        assert!(!plugins.wants_packet::<PacketReceivedEvent>(PacketEdition::Java, 1));
        register(None);
        assert!(wants(PacketEdition::Java, 2) && wants(PacketEdition::Bedrock, 1));
    }
}
