//! Built-in server for the Simple Voice Chat mod.

use std::{
    io::ErrorKind,
    net::SocketAddr,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use bytes::Bytes;
use puffkin_config::networking::NetworkingConfig;
use puffkin_protocol::{
    java::client::play::CCustomPayload,
    query,
    voice_chat::{
        COMPATIBILITY_VERSION,
        channel::{ClientboundMessage, SERVERBOUND_CHANNELS, SecretMessage, ServerboundMessage},
        datagram::{
            ClientboundVoice, Secret, ServerboundVoice, external_ping_reply, split_datagram,
        },
    },
};
use puffkin_util::text::TextComponent;
use tokio::{
    net::UdpSocket,
    time::{self, MissedTickBehavior},
};
use tracing::{debug, error, info, warn};
use uuid::Uuid;

use self::{
    binding::{accepts_query, bind, is_valid_public_address, voice_binding},
    plugins::WaitingEvents,
    registry::{Check, Group, JoinGroup, Notice, Route, VoicePermissions, VoiceRegistry},
};
use crate::{
    entity::player::Player,
    net::{DisconnectReason, java::JavaClient, query::QueryHandler},
    server::Server,
};

pub use registry::{Channel, ChannelRole};

mod binding;
mod plugins;
mod registry;

pub const SPEAK_PERMISSION: &str = "voicechat:speak";
pub const LISTEN_PERMISSION: &str = "voicechat:listen";
pub const GROUPS_PERMISSION: &str = "voicechat:groups";

/// Largest UDP payload. Windows reports an error for anything longer than the buffer.
const MAX_DATAGRAM_SIZE: usize = 65_535;
/// Heard this far beyond the distance, because the client's positions lag behind.
const DISTANCE_TOLERANCE: f64 = 1.0;
/// How often to look for players who stopped speaking, while somebody speaks.
const SPEECH_CHECK_INTERVAL: Duration = Duration::from_millis(100);

/// Port sent to a client.
///
/// A client reaches voice through the port it joined with, which a host may map to another one
/// than `bound`. That does not hold behind a proxy or with a separate or public voice address.
const fn advertised_port(
    config: &NetworkingConfig,
    public_address: &str,
    bound: u16,
    joined_through: u16,
) -> u16 {
    if config.voice_chat.address.is_some()
        || !public_address.is_empty()
        || config.proxy.enabled
        || joined_through == 0
    {
        bound
    } else {
        joined_through
    }
}

/// Carries voice between players and keeps their clients informed about each other.
pub struct VoiceChat {
    port: u16,
    /// Sent to clients. Empty to use the address they joined with.
    public_address: String,
    keep_alive: Duration,
    registry: Mutex<VoiceRegistry>,
    waiting_events: WaitingEvents,
}

impl VoiceChat {
    /// Starts voice chat if it is enabled. Returns whether its socket also answers queries.
    pub fn start(server: &Arc<Server>, java_address: SocketAddr) -> bool {
        let networking = &server.advanced_config.networking;
        if !networking.voice_chat.enabled {
            return false;
        }
        let query = &networking.query;
        let voice_address = networking.voice_chat.address.unwrap_or(java_address);
        let Some(binding) = voice_binding(voice_address, query.enabled.then_some(query.address))
        else {
            error!(
                "Voice chat is off because query uses the same UDP port on {} only. Set a different port for one of them",
                query.address.ip()
            );
            return false;
        };
        let bound = bind(binding.address).and_then(|socket| Ok((socket.local_addr()?, socket)));
        let (address, socket) = match bound {
            Ok(bound) => bound,
            Err(error) => {
                error!(
                    "Voice chat is off because UDP address {} cannot be used: {error}",
                    binding.address
                );
                return false;
            }
        };
        let config = &networking.voice_chat;
        let mut public_address = config.public_address.trim();
        if !public_address.is_empty() && !is_valid_public_address(public_address) {
            error!(
                "Ignoring the voice chat public_address \"{public_address}\" because it is not a host, host:port or port"
            );
            public_address = "";
        }
        if public_address.is_empty() {
            info!("Voice chat is listening on {address} (UDP)");
        } else {
            info!("Voice chat is listening on {address} (UDP), clients use {public_address}");
        }

        let keep_alive = Duration::from_millis(u64::from(config.keep_alive));
        let socket = Arc::new(socket);
        let query_handler = binding
            .shares_query
            .then(|| QueryHandler::new(server.clone(), socket.clone(), query.address));
        let voice_chat = Arc::new(Self {
            port: address.port(),
            public_address: public_address.to_string(),
            keep_alive,
            registry: Mutex::new(VoiceRegistry::new(
                keep_alive,
                f64::from(config.tcp_rate_limit),
            )),
            waiting_events: WaitingEvents::default(),
        });
        if server.voice_chat.set(voice_chat.clone()).is_err() {
            return false;
        }
        let voice_loop = VoiceLoop {
            voice_chat: voice_chat.clone(),
            server: server.clone(),
            socket,
            query_handler,
        };
        server.spawn_task(voice_loop.run());
        server.spawn_task(voice_chat.watch_permissions(server.clone()));
        binding.shares_query
    }

    fn registry(&self) -> MutexGuard<'_, VoiceRegistry> {
        self.registry.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Keeps speak and listen up to date. A check can run plugin code, which is too slow to do
    /// for every audio packet.
    async fn watch_permissions(self: Arc<Self>, server: Arc<Server>) {
        let mut interval = time::interval(Duration::from_secs(1));
        interval.set_missed_tick_behavior(MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                _ = interval.tick() => {}
                () = server.stop_token.cancelled() => break,
            }
            for player in server.get_all_players() {
                let id = player.gameprofile.id;
                if self.registry().is_compatible(id) {
                    let permissions = check_permissions(&server, &player);
                    self.registry().set_permissions(id, permissions);
                }
            }
            self.kick_players_without_mod(&server);
        }
    }

    fn kick_players_without_mod(&self, server: &Server) {
        let config = &server.advanced_config.networking.voice_chat;
        if !config.force_voice_chat {
            return;
        }
        let limit = Duration::from_millis(u64::from(config.login_timeout));
        let overdue = self.registry().take_overdue(limit, Instant::now());
        if overdue.is_empty() {
            return;
        }
        for player in server.player_list() {
            // The mod only exists for Java.
            if overdue.contains(&player.gameprofile.id) && player.client.java().is_some() {
                player.kick(
                    DisconnectReason::Kicked,
                    &TextComponent::text("This server requires the mod Simple Voice Chat 2.6.x."),
                );
            }
        }
    }

    pub fn player_joined(&self, server: &Server, player: &Arc<Player>) {
        let id = player.gameprofile.id;
        let mut registry = self.registry();
        let removed = registry.add_player(
            id,
            player.entity_id(),
            player.gameprofile.name.clone(),
            Arc::downgrade(player),
        );
        self.tell_plugins(&mut registry);
        broadcast_state(server, &registry, id);
        broadcast_removed_group(server, &registry, removed);
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn is_compatible(&self, id: Uuid) -> bool {
        self.registry().is_compatible(id)
    }

    pub fn player_left(&self, server: &Server, player: &Player) {
        let id = player.gameprofile.id;
        let mut registry = self.registry();
        if let Some(removed) = registry.remove_player(id, player.entity_id()) {
            self.tell_plugins(&mut registry);
            broadcast(server, &registry, &ClientboundMessage::RemoveState(id));
            broadcast_removed_group(server, &registry, removed);
        }
    }

    /// Tells `observer` about `subject` after hiding or showing them.
    pub fn visibility_changed(&self, observer: &Player, subject: Uuid) {
        let registry = self.registry();
        if !registry.is_compatible(observer.gameprofile.id) {
            return;
        }
        let Some(state) = registry.state(subject) else {
            return;
        };
        if observer.can_see(&subject) {
            send_message(observer, &ClientboundMessage::State(state));
        } else {
            send_message(observer, &ClientboundMessage::RemoveState(subject));
        }
    }

    /// Handles a plugin channel message, which may be meant for something else.
    pub fn handle_message(
        &self,
        server: &Server,
        player: &Arc<Player>,
        channel: &str,
        data: &[u8],
    ) {
        let Some(message) = ServerboundMessage::read(channel, data) else {
            return;
        };
        // Messages that were already queued still arrive after a kick.
        if player.client.closed() {
            return;
        }
        let id = player.gameprofile.id;
        if !self.registry().allow_message(id) {
            warn!(
                "{} sent too many voice chat messages",
                player.gameprofile.name
            );
            let limiter = &server.advanced_config.networking.java.packet_limiter;
            player.kick(
                DisconnectReason::Kicked,
                &TextComponent::text(limiter.kick_message.clone()),
            );
            return;
        }
        let message = match message {
            Ok(message) => message,
            Err(error) => {
                debug!("Ignoring invalid message on {channel}: {error}");
                return;
            }
        };
        if let ServerboundMessage::RequestSecret {
            compatibility_version,
        } = message
        {
            if compatibility_version == COMPATIBILITY_VERSION {
                self.connect(server, player);
            } else {
                player.send_system_message(&TextComponent::text(
                    "Voice chat on this server needs Simple Voice Chat 2.6.x.",
                ));
            }
            return;
        }

        if !self.registry().is_compatible(id) {
            return;
        }
        match message {
            ServerboundMessage::RequestSecret { .. } => {}
            ServerboundMessage::UpdateState { disabled } => {
                let mut registry = self.registry();
                if registry.set_disabled(id, disabled) {
                    self.tell_plugins(&mut registry);
                    broadcast_state(server, &registry, id);
                }
            }
            ServerboundMessage::CreateGroup {
                name,
                password,
                group_type,
            } => {
                if may_use_groups(server, player) {
                    let group = Group {
                        id: Uuid::new_v4(),
                        name,
                        password,
                        kind: group_type,
                    };
                    self.create_group(server, player, group);
                }
            }
            ServerboundMessage::JoinGroup { group, password } => {
                if may_use_groups(server, player) {
                    self.join_group(server, player, group, password.as_deref());
                }
            }
            ServerboundMessage::LeaveGroup => self.leave_group(server, player),
        }
    }

    pub(crate) fn connect(&self, server: &Server, player: &Arc<Player>) {
        let id = player.gameprofile.id;
        let permissions = check_permissions(server, player);
        let mut registry = self.registry();
        if registry.secret(id).is_some() {
            return;
        }
        registry.set_compatible(id);
        registry.set_permissions(id, permissions);
        let states: Vec<_> = registry
            .states()
            .filter(|state| state.id == id || player.can_see(&state.id))
            .cloned()
            .collect();
        send_message(player, &ClientboundMessage::States(&states));
        for group in registry.groups() {
            send_message(player, &group_message(group));
        }
        self.send_secret(server, &mut registry, player);
    }

    /// Starts a session with a new key.
    fn send_secret(&self, server: &Server, registry: &mut VoiceRegistry, player: &Player) {
        let Some(client) = player.client.java() else {
            return;
        };
        let id = player.gameprofile.id;
        let Some(secret) = Secret::generate().map(Arc::new) else {
            error!("Failed to generate a voice chat key");
            return;
        };
        if !registry.start_session(id, secret.clone()) {
            return;
        }
        let networking = &server.advanced_config.networking;
        let config = &networking.voice_chat;
        send_message(
            player,
            &ClientboundMessage::Secret(SecretMessage {
                secret: &secret,
                port: advertised_port(
                    networking,
                    &self.public_address,
                    self.port,
                    client.server_port,
                ),
                player: id,
                codec: config.codec as u8,
                mtu_size: config.mtu_size,
                max_distance: config.max_distance,
                keep_alive_ms: config.keep_alive as i32,
                groups: config.groups,
                public_address: &self.public_address,
                allow_recording: config.allow_recording,
            }),
        );
    }

    fn create_group(&self, server: &Server, player: &Player, group: Group) {
        let id = player.gameprofile.id;
        let group_id = group.id;
        let mut registry = self.registry();
        let Some(removed) = registry.create_group(id, group) else {
            return;
        };
        if let Some(group) = registry.groups().find(|group| group.id == group_id) {
            broadcast(server, &registry, &group_message(group));
        }
        finish_group_change(server, &registry, player, removed);
    }

    fn join_group(&self, server: &Server, player: &Player, group: Uuid, password: Option<&str>) {
        let mut registry = self.registry();
        match registry.join_group(player.gameprofile.id, group, password) {
            JoinGroup::Joined { removed } => {
                finish_group_change(server, &registry, player, removed);
            }
            JoinGroup::WrongPassword => send_message(
                player,
                &ClientboundMessage::JoinedGroup {
                    group: None,
                    wrong_password: true,
                },
            ),
            JoinGroup::AlreadyMember | JoinGroup::Unknown => {}
        }
    }

    fn leave_group(&self, server: &Server, player: &Player) {
        let id = player.gameprofile.id;
        let mut registry = self.registry();
        if registry
            .state(id)
            .is_some_and(|state| state.group.is_some())
        {
            let removed = registry.leave_group(id);
            finish_group_change(server, &registry, player, removed);
        }
    }
}

/// Owns the socket, so that stopping the server frees the port.
struct VoiceLoop {
    voice_chat: Arc<VoiceChat>,
    server: Arc<Server>,
    socket: Arc<UdpSocket>,
    /// Set if the socket also receives query datagrams.
    query_handler: Option<QueryHandler>,
}

impl VoiceLoop {
    async fn run(self) {
        let mut buffer = vec![0; MAX_DATAGRAM_SIZE];
        let mut interval = time::interval(self.voice_chat.keep_alive);
        interval.set_missed_tick_behavior(MissedTickBehavior::Skip);
        let mut speech_check = time::interval(SPEECH_CHECK_INTERVAL);
        speech_check.set_missed_tick_behavior(MissedTickBehavior::Skip);
        loop {
            let is_anyone_speaking = self.voice_chat.registry().is_anyone_speaking();
            tokio::select! {
                received = self.socket.recv_from(&mut buffer) => match received {
                    Ok((length, from)) => {
                        let datagram = &buffer[..length];
                        if let Some(query_handler) = &self.query_handler
                            && datagram.starts_with(&query::MAGIC.to_be_bytes())
                        {
                            if accepts_query(query_handler.address, from) {
                                query_handler.handle(datagram.to_vec(), from).await;
                            }
                        } else {
                            self.handle_datagram(datagram, from).await;
                        }
                    }
                    // Windows reports that an earlier send reached a closed port.
                    Err(error) if error.kind() == ErrorKind::ConnectionReset => {}
                    Err(error) => {
                        debug!("Failed to receive voice chat data: {error}");
                        time::sleep(Duration::from_millis(50)).await;
                    }
                },
                _ = interval.tick() => self.keep_connections_alive().await,
                _ = speech_check.tick(), if is_anyone_speaking => {
                    let mut registry = self.voice_chat.registry();
                    registry.expire_speech(Instant::now());
                    self.voice_chat.tell_plugins(&mut registry);
                }
                () = self.server.stop_token.cancelled() => break,
            }
        }
    }

    async fn send(&self, secret: &Secret, packet: &ClientboundVoice<'_>, to: SocketAddr) {
        if let Some(datagram) = secret.seal(packet)
            && let Err(error) = self.socket.send_to(&datagram, to).await
        {
            debug!("Failed to send voice chat data: {error}");
        }
    }

    async fn handle_datagram(&self, datagram: &[u8], from: SocketAddr) {
        let Some((id, payload)) = split_datagram(datagram) else {
            return;
        };
        let secret = self.voice_chat.registry().secret(id);
        let Some(secret) = secret else {
            if self
                .server
                .advanced_config
                .networking
                .voice_chat
                .allow_pings
                && let Some(reply) = external_ping_reply(id, payload)
                && let Err(error) = self.socket.send_to(reply, from).await
            {
                debug!("Failed to answer a voice chat ping: {error}");
            }
            return;
        };
        match secret.open(payload) {
            Some(ServerboundVoice::Authenticate {
                player,
                secret: claimed,
            }) => {
                if self
                    .voice_chat
                    .registry()
                    .authenticate(id, (player, claimed), from)
                {
                    self.send(&secret, &ClientboundVoice::AuthenticateAck, from)
                        .await;
                }
            }
            Some(ServerboundVoice::ConnectionCheck) => {
                let check = {
                    let mut registry = self.voice_chat.registry();
                    let check = registry.check_connection(id, from, Instant::now());
                    if check == Some(Check::Connected) {
                        self.voice_chat.tell_plugins(&mut registry);
                        broadcast_state(&self.server, &registry, id);
                    }
                    check
                };
                if check.is_some() {
                    self.send(&secret, &ClientboundVoice::ConnectionCheckAck, from)
                        .await;
                }
            }
            Some(ServerboundVoice::KeepAlive) => {
                self.voice_chat
                    .registry()
                    .keep_alive(id, from, Instant::now());
            }
            Some(ServerboundVoice::Mic {
                audio,
                sequence,
                whispering,
            }) => {
                let allowed = {
                    let mut registry = self.voice_chat.registry();
                    let allowed = registry.is_connected_from(id, from)
                        && registry.allow_audio(id)
                        && !registry.is_muted(id);
                    // The mod sends this when the player stops speaking.
                    if allowed && audio.is_empty() {
                        registry.stop_speaking(id);
                        self.voice_chat.tell_plugins(&mut registry);
                    }
                    allowed
                };
                if allowed && !audio.is_empty() {
                    self.relay_audio(id, &audio, sequence, whispering).await;
                }
            }
            Some(ServerboundVoice::Ping) | None => {}
        }
    }

    async fn relay_audio(&self, sender_id: Uuid, audio: &[u8], sequence: i64, whispering: bool) {
        let players = self.server.get_all_players();
        let Some(sender) = players
            .iter()
            .find(|player| player.gameprofile.id == sender_id)
        else {
            return;
        };
        let config = &self.server.advanced_config.networking.voice_chat;
        let distance = if whispering {
            config.whisper_distance
        } else {
            config.max_distance
        };

        // Spectating anything but a player does not count.
        let spectated = (config.spectator_player_possession && sender.is_spectator())
            .then(|| sender.camera_target_id.load())
            .flatten()
            .filter(|target| {
                *target != sender.entity_id()
                    && players.iter().any(|player| player.entity_id() == *target)
            });
        let eye_position = sender.eye_position();

        let mut receivers = Vec::new();
        let mut notices = Vec::new();
        {
            let mut registry = self.voice_chat.registry();
            let now = Instant::now();
            if registry.permissions(sender_id).speak {
                registry.speak(sender_id, now);
                self.voice_chat.tell_plugins(&mut registry);
                for player in &players {
                    let id = player.gameprofile.id;
                    let Some(route) = registry.route(sender_id, id) else {
                        continue;
                    };
                    let sound = match (route, spectated) {
                        (Route::Direct, _) => Some(Sound::Direct),
                        (Route::Proximity, Some(target)) => (player.entity_id() == target
                            && player.can_see(&sender_id))
                        .then_some(Sound::Direct),
                        (Route::Proximity, None) if is_near(sender, player, distance) => {
                            nearby_sound(
                                sender.is_spectator(),
                                player.is_spectator(),
                                config.spectator_interaction,
                            )
                        }
                        (Route::Proximity, None) => None,
                    };
                    let Some(sound) = sound else {
                        continue;
                    };
                    if !registry.permissions(id).listen {
                        if registry.notice_due(id, Notice::Listen, now) {
                            notices.push((player, "message.voicechat.no_listen_permission"));
                        }
                    } else if let Some((address, secret)) = registry.connection(id) {
                        receivers.push((sound, address, secret));
                    }
                }
            } else if registry.notice_due(sender_id, Notice::Speak, now) {
                notices.push((sender, "message.voicechat.no_speak_permission"));
            }
        }

        for (player, message) in notices {
            send_notice(player, message);
        }
        for (sound, address, secret) in receivers {
            let packet = match sound {
                Sound::Direct => ClientboundVoice::GroupSound {
                    sender: sender_id,
                    audio,
                    sequence,
                },
                Sound::Position => ClientboundVoice::LocationSound {
                    sender: sender_id,
                    position: eye_position,
                    audio,
                    sequence,
                    distance: distance as f32,
                },
                Sound::Player => ClientboundVoice::PlayerSound {
                    sender: sender_id,
                    audio,
                    sequence,
                    distance: distance as f32,
                    whispering,
                },
            };
            self.send(&secret, &packet, address).await;
        }
    }

    async fn keep_connections_alive(&self) {
        let connections = {
            let mut registry = self.voice_chat.registry();
            let expired = registry.expire(Instant::now());
            self.voice_chat.tell_plugins(&mut registry);
            for id in expired {
                broadcast_state(&self.server, &registry, id);
                // The client connects again as soon as it gets a new key.
                if let Some(player) = self
                    .server
                    .player_list()
                    .into_iter()
                    .find(|player| player.gameprofile.id == id)
                {
                    self.voice_chat
                        .send_secret(&self.server, &mut registry, &player);
                }
            }
            registry.connections()
        };
        for (address, secret) in connections {
            self.send(&secret, &ClientboundVoice::KeepAlive, address)
                .await;
        }
    }
}

/// Announces the server's channels, without which some mod loaders refuse to send on them.
#[must_use]
pub fn channel_registration() -> String {
    SERVERBOUND_CHANNELS.join("\0")
}

/// How a sound reaches a client.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sound {
    /// Without a position, as in a group or a channel of a plugin.
    Direct,
    /// From the sender's entity.
    Player,
    /// From where the sender is, because clients do not play the entity sound of a spectator.
    Position,
}

/// How a receiver in range hears the sender.
const fn nearby_sound(
    sender_spectates: bool,
    receiver_spectates: bool,
    spectator_interaction: bool,
) -> Option<Sound> {
    match (sender_spectates, receiver_spectates) {
        (true, _) if spectator_interaction => Some(Sound::Position),
        (true, false) => None,
        _ => Some(Sound::Player),
    }
}

/// Whether `receiver` is close enough to hear `sender` and allowed to notice them.
fn is_near(sender: &Player, receiver: &Player, distance: f64) -> bool {
    let reach = distance + DISTANCE_TOLERANCE;
    sender.world() == receiver.world()
        && sender
            .position()
            .squared_distance_to_vec(&receiver.position())
            <= reach * reach
        && receiver.can_see(&sender.gameprofile.id)
}

fn check_permissions(server: &Server, player: &Arc<Player>) -> VoicePermissions {
    VoicePermissions {
        speak: player.has_permission(server, SPEAK_PERMISSION),
        listen: player.has_permission(server, LISTEN_PERMISSION),
    }
}

fn may_use_groups(server: &Server, player: &Arc<Player>) -> bool {
    if !server.advanced_config.networking.voice_chat.groups {
        return false;
    }
    let allowed = player.has_permission(server, GROUPS_PERMISSION);
    if !allowed {
        send_notice(player, "message.voicechat.no_group_permission");
    }
    allowed
}

/// Shows one of the mod's own translated messages above the hotbar.
fn send_notice(player: &Player, message: &'static str) {
    player.send_system_message_raw(&TextComponent::translate(message, []), true);
}

fn group_message(group: &Group) -> ClientboundMessage<'_> {
    ClientboundMessage::AddGroup {
        id: group.id,
        name: &group.name,
        has_password: group.password.is_some(),
        group_type: group.kind,
    }
}

/// Tells everyone about the player's group, and the player that the change worked.
fn finish_group_change(
    server: &Server,
    registry: &VoiceRegistry,
    player: &Player,
    removed: Option<Uuid>,
) {
    let id = player.gameprofile.id;
    broadcast_state(server, registry, id);
    send_message(
        player,
        &ClientboundMessage::JoinedGroup {
            group: registry.state(id).and_then(|state| state.group),
            wrong_password: false,
        },
    );
    broadcast_removed_group(server, registry, removed);
}

fn broadcast_removed_group(server: &Server, registry: &VoiceRegistry, removed: Option<Uuid>) {
    if let Some(group) = removed {
        broadcast(server, registry, &ClientboundMessage::RemoveGroup(group));
    }
}

/// Sends the player's state to everyone who may know about them.
fn broadcast_state(server: &Server, registry: &VoiceRegistry, id: Uuid) {
    if let Some(state) = registry.state(id) {
        broadcast_if(
            server,
            registry,
            &ClientboundMessage::State(state),
            |player| player.gameprofile.id == id || player.can_see(&id),
        );
    }
}

fn broadcast(server: &Server, registry: &VoiceRegistry, message: &ClientboundMessage) {
    broadcast_if(server, registry, message, |_| true);
}

fn broadcast_if(
    server: &Server,
    registry: &VoiceRegistry,
    message: &ClientboundMessage,
    is_receiver: impl Fn(&Player) -> bool,
) {
    let Some(packet) = encode_message(message) else {
        return;
    };
    for player in server.player_list() {
        if registry.is_compatible(player.gameprofile.id)
            && is_receiver(&player)
            && let Some(client) = player.client.java()
        {
            client.try_enqueue_packet(packet.clone());
        }
    }
}

fn send_message(player: &Player, message: &ClientboundMessage) {
    if let Some(client) = player.client.java()
        && let Some(packet) = encode_message(message)
    {
        client.try_enqueue_packet(packet);
    }
}

fn encode_message(message: &ClientboundMessage) -> Option<Bytes> {
    let data = message.write().ok()?;
    JavaClient::encode_packet(&CCustomPayload::new(message.channel(), &data)).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn advertised_port_follows_the_join_port() {
        let mut config = NetworkingConfig::default();
        assert_eq!(advertised_port(&config, "", 25565, 30123), 30123);
        assert_eq!(advertised_port(&config, "", 25565, 0), 25565);

        config.proxy.enabled = true;
        assert_eq!(advertised_port(&config, "", 25565, 30123), 25565);

        config.proxy.enabled = false;
        assert_eq!(
            advertised_port(&config, "voice.example.com", 25565, 30123),
            25565
        );

        // An unusable public address is passed on as an empty one.
        config.voice_chat.public_address = "udp://voice.example.com".to_string();
        assert_eq!(advertised_port(&config, "", 25565, 30123), 30123);

        config.voice_chat.address = Some("0.0.0.0:24454".parse().unwrap());
        assert_eq!(advertised_port(&config, "", 24454, 30123), 24454);
    }

    #[test]
    fn only_spectators_hear_spectators_unless_allowed() {
        // Columns: the sender spectates, the receiver spectates, spectator_interaction.
        for (sender, receiver, interaction, expected) in [
            (false, false, false, Some(Sound::Player)),
            (false, true, false, Some(Sound::Player)),
            (true, false, false, None),
            (true, true, false, Some(Sound::Player)),
            (false, false, true, Some(Sound::Player)),
            (true, false, true, Some(Sound::Position)),
            (true, true, true, Some(Sound::Position)),
        ] {
            assert_eq!(
                nearby_sound(sender, receiver, interaction),
                expected,
                "{sender} {receiver} {interaction}"
            );
        }
    }
}
