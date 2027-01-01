//! What plugins know and decide about the voice chat.

use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex, MutexGuard, PoisonError, Weak},
    time::Instant,
};

use uuid::Uuid;

use super::{
    VoiceChat,
    registry::{Channel, ChannelRole, VoiceRegistry},
    send_state, show_view,
};
use crate::{
    entity::player::Player, plugin::api::events::player::PlayerVoiceChatEvent, server::Server,
};

/// Events that plugins did not get yet, by player. A player is in here while a task fires theirs.
#[derive(Default)]
pub(super) struct WaitingEvents(Mutex<HashMap<Uuid, VecDeque<PlayerVoiceChatEvent>>>);

impl WaitingEvents {
    fn lock(&self) -> MutexGuard<'_, HashMap<Uuid, VecDeque<PlayerVoiceChatEvent>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Returns whether a task has to be started that fires the events of this player.
    fn add(&self, id: Uuid, event: PlayerVoiceChatEvent) -> bool {
        let mut players = self.lock();
        let Some(events) = players.get_mut(&id) else {
            players.insert(id, VecDeque::from([event]));
            return true;
        };
        // A plugin that is too slow does not have to know about what is already over, and the list
        // stays short however often a client starts to speak.
        if (events.back()).is_some_and(|last| last.change == event.change.opposite()) {
            events.pop_back();
        } else {
            events.push_back(event);
        }
        false
    }

    /// Ends the task of this player if it returns `None`.
    fn next(&self, id: Uuid) -> Option<PlayerVoiceChatEvent> {
        let mut players = self.lock();
        let event = players.get_mut(&id)?.pop_front();
        if event.is_none() {
            players.remove(&id);
        }
        event
    }
}

/// Somebody in a channel.
#[derive(Clone)]
pub struct ChannelMember {
    pub id: Uuid,
    pub name: String,
    pub speaks: bool,
    pub listens: bool,
    pub is_speaking: bool,
    /// Set if the player is on this server.
    pub player: Option<Arc<Player>>,
}

impl VoiceChat {
    /// Whether a player has the mod, is connected with it and has not turned the voice chat off.
    #[must_use]
    pub fn is_connected(&self, player: Uuid) -> bool {
        self.registry().is_connected(player)
    }

    /// Whether a player speaks, so that others can hear them.
    #[must_use]
    pub fn is_speaking(&self, player: Uuid) -> bool {
        self.registry().is_speaking(player)
    }

    /// Lets nobody hear a player until every plugin that muted them takes it back or unloads, or
    /// until they leave the server.
    pub fn set_muted(&self, plugin: &str, player: Uuid, muted: bool) {
        let mut registry = self.registry();
        registry.set_muted(plugin, player, muted);
        self.tell_plugins(&mut registry);
    }

    /// Whether any plugin muted a player.
    #[must_use]
    pub fn is_muted(&self, player: Uuid) -> bool {
        self.registry().is_muted(player)
    }

    /// Puts a player into a channel until they leave the server, or changes what they do there.
    pub fn join_channel(&self, channel: &Channel, player: Uuid, role: ChannelRole) {
        let mut registry = self.registry();
        change_channels(&mut registry, player, |registry| {
            registry.join_channel(channel.clone(), player, role);
        });
        show_member(&registry, channel, player);
    }

    /// Returns whether the player was in the channel.
    pub fn leave_channel(&self, channel: &Channel, player: Uuid) -> bool {
        let mut registry = self.registry();
        let was_in = change_channels(&mut registry, player, |registry| {
            registry.leave_channel(channel, player)
        });
        show_member(&registry, channel, player);
        was_in
    }

    /// The players of this server in a channel.
    #[must_use]
    pub fn channel_members(&self, channel: &Channel) -> Vec<Arc<Player>> {
        let members = self.registry().channel_members(channel);
        members.iter().filter_map(Weak::upgrade).collect()
    }

    /// Everyone in a channel. With `is_shared`, that includes those on other servers.
    #[must_use]
    pub fn all_channel_members(&self, channel: &Channel, is_shared: bool) -> Vec<ChannelMember> {
        self.registry().all_channel_members(channel, is_shared)
    }

    /// Ends the channels and mutes of a plugin.
    pub(crate) fn forget_plugin(&self, plugin: &str) {
        let mut registry = self.registry();
        registry.unmute_all(plugin);
        for player in registry.players_with_channels(plugin) {
            let left = change_channels(&mut registry, player, |registry| {
                registry.leave_channels(plugin, player)
            });
            for channel in left {
                show_member(&registry, &channel, player);
            }
        }
    }

    /// Notes that a player speaks or stops. Returns the sequence number for those who hear it.
    pub(super) fn speak(
        &self,
        registry: &mut VoiceRegistry,
        player: Uuid,
        is_speaking: bool,
        sequence: i64,
        now: Instant,
    ) -> i64 {
        if is_speaking {
            registry.speak(player, now);
        } else {
            registry.stop_speaking(player);
        }
        self.tell_plugins(registry);
        let continued = registry.sequence(player, None, sequence, now);
        continued.unwrap_or(sequence)
    }

    /// Fires events for what changed. The registry stays locked, so that they are in order.
    pub(super) fn tell_plugins(&self, registry: &mut VoiceRegistry) {
        for change in registry.take_changes() {
            let Some(player) = change.player.upgrade() else {
                continue;
            };
            let Some(server) = player.world().server.upgrade() else {
                continue;
            };
            if !server.plugin_manager.has_handlers::<PlayerVoiceChatEvent>() {
                continue;
            }
            let event = PlayerVoiceChatEvent {
                player,
                change: change.kind,
            };
            if self.waiting_events.add(change.id, event) {
                let events = server.clone();
                server.spawn_task(async move { fire_events(&events, change.id).await });
            }
        }
    }
}

/// Changes the channels of a player, and shows them what that changes.
fn change_channels<T>(
    registry: &mut VoiceRegistry,
    id: Uuid,
    change: impl FnOnce(&mut VoiceRegistry) -> T,
) -> T {
    let Some(player) = registry.client(id) else {
        return change(registry);
    };
    let before = registry.view(id);
    let result = change(registry);
    show_view(registry, &player, &before);
    result
}

/// Shows the others in a channel whether a player is in it.
fn show_member(registry: &VoiceRegistry, channel: &Channel, id: Uuid) {
    let viewers = registry.viewers(channel).into_iter();
    send_state(registry, id, viewers.filter(|viewer| *viewer != id));
}

/// Fires one event after the other, so that a slow plugin does not get them in another order.
async fn fire_events(server: &Arc<Server>, player: Uuid) {
    let Some(voice_chat) = server.voice_chat.get() else {
        return;
    };
    while let Some(event) = voice_chat.waiting_events.next(player) {
        server.plugin_manager.fire(server, event).await;
    }
}

#[cfg(test)]
mod tests {
    use std::{
        error::Error,
        net::SocketAddr,
        time::{Duration, Instant},
    };

    use puffkin_data::dimension::Dimension;
    use puffkin_protocol::voice_chat::datagram::Secret;
    use tokio::sync::Semaphore;

    use super::*;
    use crate::{
        plugin::{
            BoxFuture, EventPriority, EventRwHandler,
            api::events::player::VoiceChatChange::{
                self, Connected, Disconnected, StartedSpeaking, StoppedSpeaking,
            },
        },
        test_support::{java_sound_recipient, server, wait_until},
    };

    /// Needs a permit for every event.
    struct SlowPlugin {
        permits: Semaphore,
        changes: Mutex<Vec<VoiceChatChange>>,
    }

    impl EventRwHandler<PlayerVoiceChatEvent> for SlowPlugin {
        fn handle<'a>(
            &'a self,
            _server: &'a Arc<Server>,
            event: &'a mut PlayerVoiceChatEvent,
        ) -> BoxFuture<'a, ()> {
            Box::pin(async move {
                self.changes().push(event.change);
                if let Ok(permit) = self.permits.acquire().await {
                    permit.forget();
                }
            })
        }
    }

    impl SlowPlugin {
        fn changes(&self) -> MutexGuard<'_, Vec<VoiceChatChange>> {
            self.changes.lock().unwrap_or_else(PoisonError::into_inner)
        }

        async fn expect(&self, expected: &[VoiceChatChange]) -> Result<(), &'static str> {
            wait_until(Duration::from_secs(10), || *self.changes() == expected).await
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_slow_plugin_gets_events_in_order_without_what_is_over() -> Result<(), Box<dyn Error>>
    {
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, _peer) = java_sound_recipient(&server, &world, "player")?;
        let plugin = Arc::new(SlowPlugin {
            permits: Semaphore::new(0),
            changes: Mutex::default(),
        });
        (server.plugin_manager).register_blocking(plugin.clone(), EventPriority::Normal, None);
        let localhost = SocketAddr::from(([127, 0, 0, 1], 0));
        VoiceChat::start(&server, localhost);
        let voice_chat = server.voice_chat.get().ok_or("the voice chat is off")?;
        voice_chat.player_joined(&player);

        let (id, now) = (player.gameprofile.id, Instant::now());
        let change = |change: &dyn Fn(&mut VoiceRegistry)| {
            let mut registry = voice_chat.registry();
            change(&mut registry);
            voice_chat.tell_plugins(&mut registry);
        };
        let secret = Arc::new(Secret::from_bytes([7; 16]).ok_or("no secret")?);
        change(&|registry| {
            registry.start_session(id, secret.clone());
            registry.authenticate(id, (id, [7; 16]), localhost);
            registry.check_connection(id, localhost, now);
        });
        plugin.expect(&[Connected]).await?;
        // The server itself would end the speech half a second after this.
        let spoken = now + Duration::from_secs(3600);
        for _ in 0..3 {
            change(&|registry| registry.speak(id, spoken));
            change(&|registry| registry.stop_speaking(id));
        }
        change(&|registry| registry.speak(id, spoken));
        plugin.permits.add_permits(1);
        plugin.expect(&[Connected, StartedSpeaking]).await?;

        voice_chat.player_left(&player);
        plugin.permits.add_permits(3);
        let expected = [Connected, StartedSpeaking, StoppedSpeaking, Disconnected];
        plugin.expect(&expected).await?;
        world.level.shutdown().await;
        Ok(())
    }
}
