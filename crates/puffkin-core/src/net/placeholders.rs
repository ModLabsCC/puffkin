//! Keeps the placeholders on a client's screen up to date.
//!
//! The server only knows texts with their placeholders. The task that writes a client's packets
//! fills them in and remembers those that stay on the screen.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
    time::Duration,
};

use arc_swap::ArcSwap;
use bytes::Bytes;
use puffkin_util::text::TextComponent;
use tokio::{
    task::JoinHandle,
    time::{Instant, sleep_until},
};

use crate::{entity::player::Player, placeholder, server::Server};

/// How long the client shows a value at least.
const REFRESH_INTERVAL: Duration = Duration::from_secs(1);

/// The player of a connection, once there is one.
pub(super) type ClientPlayer = ArcSwap<Option<Arc<Player>>>;

type Values = HashMap<String, TextComponent>;

struct Shown {
    names: HashSet<String>,
    /// Show the text again. Empty for items, which only the server knows the place of.
    packets: Vec<Bytes>,
}

/// The texts with placeholders on a client's screen, by where they are.
pub(super) struct ShownPlaceholders<K> {
    /// What placeholders stood for when they were last asked for. Those without a value have None.
    values: HashMap<String, Option<TextComponent>>,
    shown: BTreeMap<K, Shown>,
    /// The placeholders of which the client still shows an older value.
    changed: HashSet<String>,
    refresh: Option<JoinHandle<(HashSet<String>, Values)>>,
    next_refresh: Instant,
}

impl<K: Ord> ShownPlaceholders<K> {
    pub fn new() -> Self {
        Self {
            values: HashMap::new(),
            shown: BTreeMap::new(),
            changed: HashSet::new(),
            refresh: None,
            next_refresh: Instant::now() + REFRESH_INTERVAL,
        }
    }

    /// Whether the client shows no placeholder at all.
    pub fn is_empty(&self) -> bool {
        self.shown.is_empty()
    }

    /// Remembers a text and the packets that show it again, or forgets it if it has no
    /// placeholders. `packets` are empty for an item.
    pub fn show(&mut self, key: K, names: HashSet<String>, packets: Vec<Bytes>) {
        if names.is_empty() {
            self.hide(&key);
        } else {
            self.shown.insert(key, Shown { names, packets });
        }
    }

    /// The placeholders in the text at a place.
    pub fn names(&self, key: &K) -> Option<&HashSet<String>> {
        self.shown.get(key).map(|shown| &shown.names)
    }

    pub fn hide(&mut self, key: &K) {
        self.shown.remove(key);
    }

    pub fn hide_all(&mut self, mut hidden: impl FnMut(&K) -> bool) {
        self.shown.retain(|key, _| !hidden(key));
    }

    pub fn value(&self, name: &str) -> Option<TextComponent> {
        self.values.get(name).cloned().flatten()
    }

    /// Whether to ask for the value again before it is sent. Texts that the client can't update
    /// later are `fixed`, so they never get an older one.
    pub fn is_unknown(&self, name: &str, fixed: bool) -> bool {
        self.values
            .get(name)
            .is_none_or(|value| fixed && value.is_some())
    }

    pub async fn ask(&mut self, player: &ClientPlayer, names: HashSet<String>) {
        let values = match player_and_server(player) {
            Some((player, server)) => placeholder::values(&server, Some(&player), &names).await,
            None => Values::new(),
        };
        self.store(names, values);
    }

    fn store(&mut self, names: HashSet<String>, mut values: Values) {
        for name in names {
            let value = values.remove(&name);
            let before = self.values.insert(name.clone(), value.clone());
            if before.is_some_and(|before| before != value) {
                self.changed.insert(name);
            }
        }
    }

    /// Waits until values change, and returns the packets with them, still to be filled in.
    ///
    /// Nothing gets lost if this is dropped while it waits.
    pub async fn changed(&mut self, player: &ClientPlayer) -> Vec<Bytes> {
        loop {
            if let Some(refresh) = &mut self.refresh {
                let refreshed = refresh.await;
                self.refresh = None;
                if let Ok((names, values)) = refreshed {
                    self.store(names, values);
                }
            } else if self.shown.is_empty() && self.values.is_empty() {
                std::future::pending::<()>().await;
            } else {
                sleep_until(self.next_refresh).await;
                self.next_refresh = Instant::now() + REFRESH_INTERVAL;
                self.start_refresh(player);
            }
            let packets = self.take_changed(player);
            if !packets.is_empty() {
                return packets;
            }
        }
    }

    fn start_refresh(&mut self, player: &ClientPlayer) {
        let names = self.shown.values().flat_map(|shown| &shown.names);
        let names: HashSet<_> = names.cloned().collect();
        self.values.retain(|name, _| names.contains(name));
        if names.is_empty() {
            return;
        }
        if let Some((player, server)) = player_and_server(player) {
            self.refresh = Some(tokio::spawn(async move {
                let values = placeholder::values(&server, Some(&player), &names).await;
                (names, values)
            }));
        }
    }

    /// The packets that show one of these placeholders again, none for an item.
    pub fn with_one_of<'a>(
        &'a self,
        names: &'a HashSet<String>,
    ) -> impl Iterator<Item = &'a [Bytes]> {
        let shown = self.shown.values();
        let shown = shown.filter(|shown| !shown.names.is_disjoint(names));
        shown.map(|shown| &shown.packets[..])
    }

    fn take_changed(&mut self, player: &ClientPlayer) -> Vec<Bytes> {
        let changed = std::mem::take(&mut self.changed);
        if changed.is_empty() {
            return Vec::new();
        }
        let packets = self.with_one_of(&changed).flatten().cloned().collect();
        let in_items = self.with_one_of(&changed).any(<[_]>::is_empty);
        if in_items && let Some(player) = &**player.load() {
            player.show_items_again(changed);
        }
        packets
    }
}

pub(super) fn player_and_server(player: &ClientPlayer) -> Option<(Arc<Player>, Arc<Server>)> {
    let player = Option::clone(&player.load())?;
    let server = player.world().server.upgrade()?;
    Some((player, server))
}

#[cfg(test)]
pub(super) mod test_value {
    use std::marker::PhantomData;

    use super::*;
    use crate::plugin::{
        BoxFuture, DynEventHandler, EventPriority, EventRwHandler, Payload, TypedEventRwHandler,
        placeholders::{PlaceholderHandler, PlaceholderRequest},
    };

    /// What `%test_name%` stands for.
    pub type TestValue = Arc<ArcSwap<&'static str>>;

    struct Answer(TestValue);

    impl EventRwHandler<PlaceholderRequest> for Answer {
        fn handle<'a>(
            &'a self,
            _server: &'a Arc<Server>,
            request: &'a mut PlaceholderRequest,
        ) -> BoxFuture<'a, ()> {
            request.value = Some(TextComponent::text(**self.0.load()));
            Box::pin(async {})
        }
    }

    pub fn register(server: &Server) -> Result<TestValue, String> {
        let value: TestValue = Arc::new(ArcSwap::from_pointee("first"));
        let handler = TypedEventRwHandler {
            handler: Arc::new(Answer(value.clone())),
            priority: EventPriority::Normal,
            source: None,
            _phantom: PhantomData,
        };
        let handler: Arc<dyn DynEventHandler> =
            Arc::new(PlaceholderHandler::new("test", "name", handler)?);
        let event = PlaceholderRequest::get_name_static();
        server.plugin_manager.register_dyn(event, &handler);
        Ok(value)
    }
}
