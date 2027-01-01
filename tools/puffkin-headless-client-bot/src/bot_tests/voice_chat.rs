use std::{
    collections::HashMap,
    io,
    net::SocketAddr,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use aws_lc_rs::aead::{AES_128_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use puffkin_core::{
    entity::{EntityBase, player::Player},
    net::voice_chat::{
        Channel, ChannelRole, GROUPS_PERMISSION, LISTEN_PERMISSION, SPEAK_PERMISSION, VoiceChat,
    },
    plugin::{
        BoxFuture, EventPriority, EventRwHandler,
        events::player::{PlayerVoiceChatEvent, VoiceChatChange},
    },
    server::Server,
};
use puffkin_data::packet::CURRENT_MC_VERSION;
use puffkin_protocol::{
    RawPacket,
    java::{
        client::play::{CCustomPayload, CPlayDisconnect, CSystemChatMessage},
        server::play::SCustomPayload,
    },
    packet::MultiVersionJavaPacket,
    ser::NetworkReadSliceExt,
};
use puffkin_util::GameMode;
use tokio::{
    net::UdpSocket,
    task::JoinSet,
    time::{MissedTickBehavior, timeout},
};
use uuid::Uuid;

use crate::bot::HeadlessBot;

const MIC: u8 = 1;
const PLAYER_SOUND: u8 = 2;
const GROUP_SOUND: u8 = 3;
const LOCATION_SOUND: u8 = 4;
const AUTHENTICATE: u8 = 5;
const KEEP_ALIVE: u8 = 8;
const CONNECTION_CHECK: u8 = 9;
const CONNECTION_CHECK_ACK: u8 = 10;
const AUDIO: [u8; 3] = [1, 2, 3];
/// How long to listen for a sound that should not arrive, or that a permission may still block.
const HEARING_TIME: Duration = Duration::from_millis(250);
/// Permissions apply within about a second.
const PERMISSION_TIME: Duration = Duration::from_secs(5);
const MESSAGE_TIME: Duration = Duration::from_secs(10);

/// Forwards voice like a protection service: clients only know its address, and the server
/// sees another port of the same host for each of them.
pub struct VoiceRelay {
    pub address: SocketAddr,
    socket: Arc<UdpSocket>,
}

impl VoiceRelay {
    pub async fn bind() -> io::Result<Self> {
        let socket = Arc::new(UdpSocket::bind("127.0.0.1:0").await?);
        Ok(Self {
            address: socket.local_addr()?,
            socket,
        })
    }

    async fn run(&self, server: SocketAddr) -> io::Result<()> {
        let mut upstreams: HashMap<SocketAddr, Arc<UdpSocket>> = HashMap::new();
        let mut replies = JoinSet::new();
        let mut buffer = [0; 2048];
        loop {
            let (length, client) = self.socket.recv_from(&mut buffer).await?;
            let upstream = if let Some(upstream) = upstreams.get(&client) {
                upstream.clone()
            } else {
                let upstream = Arc::new(UdpSocket::bind("127.0.0.1:0").await?);
                upstream.connect(server).await?;
                upstreams.insert(client, upstream.clone());
                let (from_server, to_client) = (upstream.clone(), self.socket.clone());
                replies.spawn(async move {
                    let mut buffer = [0; 2048];
                    while let Ok(length) = from_server.recv(&mut buffer).await {
                        if to_client.send_to(&buffer[..length], client).await.is_err() {
                            break;
                        }
                    }
                });
                upstream
            };
            upstream.send(&buffer[..length]).await?;
        }
    }
}

/// A player with the voice chat mod, written against the wire format rather than the server's
/// own encoder.
struct VoiceBot {
    bot: HeadlessBot,
    player: Arc<Player>,
    socket: UdpSocket,
    server_address: SocketAddr,
    key: [u8; 16],
    sequence: i64,
}

impl VoiceBot {
    async fn connect(server: &Server, addr: SocketAddr, name: &str) -> Result<Self, String> {
        let mut bot = HeadlessBot::connect_and_join(addr, name).await?;
        let player = server
            .get_player_by_name(name)
            .ok_or("Missing voice chat player")?;
        send_message(&mut bot, "voicechat:request_secret", &20i32.to_be_bytes()).await?;
        let secret = next_message(&mut bot, "voicechat:secret").await?;
        let key = *secret.first_chunk().ok_or("Short voice chat secret")?;
        if secret.get(16..20) != Some(&u32::from(addr.port()).to_be_bytes()) {
            return Err(format!("{name} was not sent the voice chat port"));
        }
        // Key, port, player, codec, packet size, distance and keep-alive are 53 bytes, then come
        // the groups setting and the address with its length.
        let server_address = secret
            .get(54)
            .and_then(|length| secret.get(55..55 + usize::from(*length)))
            .and_then(|address| std::str::from_utf8(address).ok())
            .and_then(|address| address.parse().ok())
            .ok_or("Invalid public voice chat address")?;

        let socket = UdpSocket::bind("127.0.0.1:0")
            .await
            .map_err(|err| format!("Failed to bind a voice chat socket: {err}"))?;
        let voice = Self {
            bot,
            player,
            socket,
            server_address,
            key,
            sequence: 0,
        };
        voice.authenticate(&voice.socket).await?;
        voice.send(&voice.socket, &[CONNECTION_CHECK]).await?;
        voice
            .receive(MESSAGE_TIME, |packet| packet == [CONNECTION_CHECK_ACK])
            .await?
            .ok_or("Voice chat connection was not confirmed")?;
        Ok(voice)
    }

    async fn authenticate(&self, socket: &UdpSocket) -> Result<(), String> {
        let mut packet = vec![AUTHENTICATE];
        packet.extend(self.player.gameprofile.id.as_bytes());
        packet.extend(self.key);
        self.send(socket, &packet).await
    }

    fn cipher(&self) -> Result<LessSafeKey, String> {
        UnboundKey::new(&AES_128_GCM, &self.key)
            .map(LessSafeKey::new)
            .map_err(|_| "Invalid voice chat key".to_string())
    }

    async fn send(&self, socket: &UdpSocket, packet: &[u8]) -> Result<(), String> {
        let iv = [7; 12];
        let mut encrypted = packet.to_vec();
        self.cipher()?
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(iv),
                Aad::empty(),
                &mut encrypted,
            )
            .map_err(|_| "Failed to encrypt a voice chat packet")?;
        let mut datagram = vec![0xFF];
        datagram.extend(self.player.gameprofile.id.as_bytes());
        // Every packet here is shorter than 128 bytes, so its VarInt length is one byte.
        datagram.push((iv.len() + encrypted.len()) as u8);
        datagram.extend(iv);
        datagram.extend(encrypted);
        socket
            .send_to(&datagram, self.server_address)
            .await
            .map(|_| ())
            .map_err(|err| format!("Failed to send a voice chat packet: {err}"))
    }

    /// The next decrypted packet that matches, or `None` if there is none in time.
    async fn receive(
        &self,
        time: Duration,
        matches: impl Fn(&[u8]) -> bool,
    ) -> Result<Option<Vec<u8>>, String> {
        let cipher = self.cipher()?;
        let deadline = Instant::now() + time;
        let mut buffer = [0; 256];
        while let Ok(received) = timeout(
            deadline.saturating_duration_since(Instant::now()),
            self.socket.recv_from(&mut buffer),
        )
        .await
        {
            let (length, _) = received.map_err(|err| format!("Voice chat socket failed: {err}"))?;
            let (iv, encrypted) = buffer
                .get_mut(2..length)
                .and_then(<[u8]>::split_first_chunk_mut)
                .ok_or("Short voice chat datagram")?;
            let packet = cipher
                .open_in_place(Nonce::assume_unique_for_key(*iv), Aad::empty(), encrypted)
                .map_err(|_| "Failed to decrypt a voice chat packet")?;
            if matches(packet) {
                return Ok(Some(packet.to_vec()));
            }
        }
        Ok(None)
    }

    /// Without audio, this says that the player stopped speaking.
    async fn send_audio(&self, socket: &UdpSocket, audio: &[u8]) -> Result<(), String> {
        let mut packet = vec![MIC, audio.len() as u8];
        packet.extend(audio);
        packet.extend(self.sequence.to_be_bytes());
        packet.push(0);
        self.send(socket, &packet).await
    }

    /// Speaks from `socket` and returns the kind of sound that `listener` hears.
    async fn speak(
        &mut self,
        socket: Option<&UdpSocket>,
        listener: &Self,
        time: Duration,
    ) -> Result<Option<u8>, String> {
        for voice in [&*self, listener] {
            voice.send(&voice.socket, &[KEEP_ALIVE]).await?;
        }
        self.sequence += 1;
        self.send_audio(socket.unwrap_or(&self.socket), &AUDIO)
            .await?;

        // Channel, sender, the position of a location sound, audio, then the sequence number.
        let source = self.player.gameprofile.id.as_bytes().repeat(2);
        let eyes = self.player.eye_position();
        let position = [eyes.x, eyes.y, eyes.z].map(f64::to_be_bytes).concat();
        let mut sound = vec![AUDIO.len() as u8];
        sound.extend(AUDIO);
        sound.extend(self.sequence.to_be_bytes());
        let heard = listener
            .receive(time, |packet| {
                let Some((kind, fields)) = packet.split_first() else {
                    return false;
                };
                let expected = if *kind == LOCATION_SOUND {
                    [&source[..], &position, &sound].concat()
                } else {
                    [&source[..], &sound].concat()
                };
                fields.starts_with(&expected)
            })
            .await?;
        Ok(heard.map(|packet| packet[0]))
    }

    async fn expect(
        &mut self,
        listener: &Self,
        expected: Option<u8>,
        case: &str,
    ) -> Result<(), String> {
        let time = if expected.is_some() {
            MESSAGE_TIME
        } else {
            HEARING_TIME
        };
        self.expect_within(time, listener, expected, case).await
    }

    async fn expect_within(
        &mut self,
        time: Duration,
        listener: &Self,
        expected: Option<u8>,
        case: &str,
    ) -> Result<(), String> {
        let heard = self.speak(None, listener, time).await?;
        if heard == expected {
            Ok(())
        } else {
            Err(format!(
                "voice_chat: {case}: heard {heard:?}, expected {expected:?}"
            ))
        }
    }

    /// Like [`Self::expect`], but waits for a permission change to apply.
    async fn expect_soon(
        &mut self,
        listener: &Self,
        expected: Option<u8>,
        case: &str,
    ) -> Result<(), String> {
        let deadline = Instant::now() + PERMISSION_TIME;
        loop {
            let result = self
                .expect_within(HEARING_TIME, listener, expected, case)
                .await;
            if result.is_ok() || Instant::now() >= deadline {
                return result;
            }
            // Speaking faster would run into the server's rate limit.
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    async fn expect_notice(&mut self, key: &str) -> Result<(), String> {
        next_packet_with(&mut self.bot, key, |packet| {
            (packet.id == CSystemChatMessage::to_id(CURRENT_MC_VERSION)
                && packet
                    .payload
                    .windows(key.len())
                    .any(|text| text == key.as_bytes()))
            .then_some(())
        })
        .await
    }
}

/// Waits until the server disconnects `bot` for a reason that contains `reason`.
async fn expect_kick(bot: &mut HeadlessBot, reason: &str) -> Result<(), String> {
    next_packet_with(bot, reason, |packet| {
        (packet.id == CPlayDisconnect::to_id(CURRENT_MC_VERSION)
            && packet
                .payload
                .windows(reason.len())
                .any(|text| text == reason.as_bytes()))
        .then_some(())
    })
    .await
}

/// Pings voice chat from outside the game.
async fn check_ping(relay: SocketAddr) -> Result<(), String> {
    let mut ping = vec![0xFF];
    ping.extend(0x58bc_9ae9_c7a8_45e4_a11c_efbb_6719_9425u128.to_be_bytes());
    ping.push(24);
    ping.extend([5; 24]);
    let mut buffer = [0; 64];
    let ask = async {
        let socket = UdpSocket::bind("127.0.0.1:0").await?;
        socket.send_to(&ping, relay).await?;
        socket.recv(&mut buffer).await
    };
    let length = timeout(MESSAGE_TIME, ask)
        .await
        .map_err(|_| "voice_chat: a ping was not answered")?
        .map_err(|err| format!("voice_chat: ping failed: {err}"))?;
    if buffer[..length] == [5; 24] {
        Ok(())
    } else {
        Err("voice_chat: unexpected answer to a ping".to_string())
    }
}

async fn send_message(bot: &mut HeadlessBot, channel: &str, data: &[u8]) -> Result<(), String> {
    bot.send_packet(&SCustomPayload { channel, data }).await
}

async fn next_message(bot: &mut HeadlessBot, channel: &str) -> Result<Vec<u8>, String> {
    next_packet_with(bot, channel, |packet| {
        let mut data = &packet.payload[..];
        (packet.id == CCustomPayload::to_id(CURRENT_MC_VERSION)
            && data.get_str_borrowed().is_ok_and(|name| name == channel))
        .then(|| data.to_vec())
    })
    .await
}

/// Waits for a packet that `read` accepts, however many others arrive before it.
async fn next_packet_with<T>(
    bot: &mut HeadlessBot,
    expected: &str,
    read: impl Fn(&RawPacket) -> Option<T>,
) -> Result<T, String> {
    let name = bot.name.clone();
    timeout(MESSAGE_TIME, async {
        loop {
            if let Some(result) = read(&bot.next_packet().await?) {
                return Ok(result);
            }
        }
    })
    .await
    .map_err(|_| format!("voice_chat: {name} did not receive {expected}"))?
}

/// Asks for the basic status on the port that voice chat uses.
async fn check_query(addr: SocketAddr) -> Result<(), String> {
    const SESSION: [u8; 4] = [1, 2, 3, 4];
    let ask = async {
        let socket = UdpSocket::bind("127.0.0.1:0").await?;
        let mut buffer = [0; 512];
        socket
            .send_to(&[&[0xFE, 0xFD, 9][..], &SESSION].concat(), addr)
            .await?;
        let length = socket.recv(&mut buffer).await?;
        let token: i32 = String::from_utf8_lossy(&buffer[5..length])
            .trim_end_matches('\0')
            .parse()
            .unwrap_or_default();
        socket
            .send_to(
                &[&[0xFE, 0xFD, 0][..], &SESSION, &token.to_be_bytes()].concat(),
                addr,
            )
            .await?;
        let length = socket.recv(&mut buffer).await?;
        std::io::Result::Ok(buffer[..length].to_vec())
    };
    let status = timeout(MESSAGE_TIME, ask)
        .await
        .map_err(|_| "voice_chat: query on the shared port did not answer")?
        .map_err(|err| format!("voice_chat: query failed: {err}"))?;
    if status.starts_with(&[&[0][..], &SESSION].concat()) {
        Ok(())
    } else {
        Err(format!("voice_chat: unexpected query status {status:?}"))
    }
}

pub async fn run_voice_chat_test(
    server: &Arc<Server>,
    addr: SocketAddr,
    relay: &VoiceRelay,
    summary_lines: &mut Vec<String>,
) -> Result<(), String> {
    // Plugin messages are handled in the tick. It has its own task, as slow ticks would otherwise
    // keep the bots and the relay from running.
    let mut ticker = JoinSet::new();
    let ticked_server = server.clone();
    ticker.spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_millis(50));
        interval.set_missed_tick_behavior(MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            ticked_server.tick();
        }
    });
    let result = tokio::select! {
        result = check_voice_chat(server, addr) => result,
        result = relay.run(addr) => Err(format!("voice_chat: the relay stopped: {result:?}")),
        Some(result) = ticker.join_next() => {
            Err(format!("voice_chat: the ticker stopped: {result:?}"))
        }
    };
    ticker.shutdown().await;
    result?;
    summary_lines.push("[PASS] bot:voice_chat".to_string());
    Ok(())
}

/// A plugin that remembers what happens in the voice chat.
#[derive(Default)]
struct Listener(Mutex<Vec<(String, VoiceChatChange)>>);

impl EventRwHandler<PlayerVoiceChatEvent> for Listener {
    fn handle<'a>(
        &'a self,
        _server: &'a Arc<Server>,
        event: &'a mut PlayerVoiceChatEvent,
    ) -> BoxFuture<'a, ()> {
        let name = event.player.gameprofile.name.clone();
        self.changes().push((name, event.change));
        Box::pin(std::future::ready(()))
    }
}

impl Listener {
    fn changes(&self) -> MutexGuard<'_, Vec<(String, VoiceChatChange)>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits until exactly this happened since the last call.
    async fn expect(&self, name: &str, expected: &[VoiceChatChange]) -> Result<(), String> {
        let expected = expected.iter().map(|change| (name.to_owned(), *change));
        let expected: Vec<_> = expected.collect();
        let deadline = Instant::now() + MESSAGE_TIME;
        while *self.changes() != expected {
            if Instant::now() >= deadline {
                let changes = self.changes();
                return Err(format!(
                    "voice_chat: plugins got {changes:?} instead of {expected:?}"
                ));
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        self.changes().clear();
        Ok(())
    }

    /// Forgets what happened once the last sound of a player is over.
    async fn wait_for_silence(&self, voice_chat: &VoiceChat, id: Uuid) -> Result<(), String> {
        let is_over = async {
            while voice_chat.is_speaking(id) || !self.ends_with(VoiceChatChange::StoppedSpeaking) {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        (timeout(MESSAGE_TIME, is_over).await)
            .map_err(|_| "voice_chat: a player speaks without an end")?;
        self.changes().clear();
        Ok(())
    }

    fn ends_with(&self, change: VoiceChatChange) -> bool {
        (self.changes().last()).is_some_and(|(_, last)| *last == change)
    }
}

/// What plugins can do with players who are too far apart to hear each other.
async fn check_plugins(
    voice_chat: &VoiceChat,
    listener: &Listener,
    anna: &mut VoiceBot,
    ben: &VoiceBot,
) -> Result<(), String> {
    use VoiceChatChange::{StartedSpeaking, StoppedSpeaking};

    let (anna_id, ben_id) = (anna.player.gameprofile.id, ben.player.gameprofile.id);
    let name = anna.player.gameprofile.name.clone();
    let channel = Channel {
        owner: "test".to_string(),
        name: "call".to_string(),
    };
    let role = ChannelRole {
        speaks: true,
        listens: true,
        is_private: true,
        is_shared: false,
        shown_as: None,
    };
    if !voice_chat.is_connected(anna_id) {
        return Err("voice_chat: a player who can speak is not connected".to_string());
    }
    // The last sound of the checks before this has to be over.
    listener.wait_for_silence(voice_chat, anna_id).await?;
    for id in [anna_id, ben_id] {
        voice_chat.join_channel(&channel, id, role.clone());
    }
    anna.expect(ben, Some(GROUP_SOUND), "in a channel of a plugin")
        .await?;
    listener.expect(&name, &[StartedSpeaking]).await?;
    anna.send_audio(&anna.socket, &[]).await?;
    listener.expect(&name, &[StoppedSpeaking]).await?;

    anna.expect(ben, Some(GROUP_SOUND), "speaking again")
        .await?;
    voice_chat.set_muted("test", anna_id, true);
    listener
        .expect(&name, &[StartedSpeaking, StoppedSpeaking])
        .await?;
    anna.expect(ben, None, "muted").await?;
    listener.expect(&name, &[]).await?;
    voice_chat.set_muted("test", anna_id, false);

    // The packet that ends the speech can get lost.
    anna.expect(
        ben,
        Some(GROUP_SOUND),
        "allowed to speak again by the plugin",
    )
    .await?;
    listener
        .expect(&name, &[StartedSpeaking, StoppedSpeaking])
        .await?;

    voice_chat.leave_channel(&channel, ben_id);
    anna.expect(ben, None, "after the listener left the channel")
        .await?;
    let far = ben.player.position();
    ben.player.get_entity().set_pos(anna.player.position());
    anna.expect(ben, None, "nearby during a private call")
        .await?;
    voice_chat.leave_channel(&channel, anna_id);
    anna.expect(ben, Some(PLAYER_SOUND), "nearby after the call")
        .await?;
    ben.player.get_entity().set_pos(far);
    Ok(())
}

async fn check_voice_chat(server: &Arc<Server>, addr: SocketAddr) -> Result<(), String> {
    if !VoiceChat::start(server, addr) {
        return Err("Voice chat did not share its port with query".to_string());
    }
    let voice_chat = server.voice_chat.get().ok_or("Voice chat is off")?;
    let listener = Arc::new(Listener::default());
    (server.plugin_manager).register_blocking(listener.clone(), EventPriority::Normal, None);
    let mut anna = VoiceBot::connect(server, addr, "VoiceAnna").await?;
    let mut ben = VoiceBot::connect(server, addr, "VoiceBen").await?;
    anna.expect(&ben, Some(PLAYER_SOUND), "nearby").await?;
    check_query(addr).await?;
    check_ping(anna.server_address).await?;

    // Knowing the key is not enough to speak from somewhere else.
    let elsewhere = UdpSocket::bind("127.0.0.1:0")
        .await
        .map_err(|err| format!("Failed to bind a voice chat socket: {err}"))?;
    anna.authenticate(&elsewhere).await?;
    if anna
        .speak(Some(&elsewhere), &ben, HEARING_TIME)
        .await?
        .is_some()
    {
        return Err("voice_chat: heard a player from an unknown address".to_string());
    }
    anna.expect(&ben, Some(PLAYER_SOUND), "after a takeover attempt")
        .await?;

    ben.player.hide_player(&anna.player);
    anna.expect(&ben, None, "hidden from the listener").await?;
    ben.player.show_player(&anna.player);
    anna.expect(&ben, Some(PLAYER_SOUND), "shown again").await?;

    let near = ben.player.position();
    ben.player
        .get_entity()
        .set_pos(near.add_raw(60.0, 0.0, 0.0));
    anna.expect(&ben, None, "out of range").await?;

    ben.player.get_entity().set_pos(near);
    anna.player.set_gamemode(GameMode::Spectator);
    anna.expect(&ben, Some(LOCATION_SOUND), "spectating")
        .await?;
    anna.player.set_camera_entity_id(ben.player.entity_id());
    anna.expect(&ben, Some(GROUP_SOUND), "spectating the listener")
        .await?;
    anna.player.reset_camera();
    anna.player.set_gamemode(GameMode::Survival);
    ben.player
        .get_entity()
        .set_pos(near.add_raw(60.0, 0.0, 0.0));

    check_plugins(voice_chat, &listener, &mut anna, &ben).await?;

    // A normal group named "g" without a password.
    let create_group = [1, b'g', 0, 0, 0];
    send_message(&mut anna.bot, "voicechat:create_group", &create_group).await?;
    let joined = next_message(&mut anna.bot, "voicechat:joined_group").await?;
    let mut join_group = joined.get(1..17).ok_or("Group was not created")?.to_vec();
    join_group.push(0);

    let permissions = &server.permission_manager;
    let (anna_id, ben_id) = (anna.player.gameprofile.id, ben.player.gameprofile.id);
    permissions.set_permission(ben_id, GROUPS_PERMISSION, false);
    send_message(&mut ben.bot, "voicechat:set_group", &join_group).await?;
    ben.expect_notice("message.voicechat.no_group_permission")
        .await?;
    anna.expect(&ben, None, "without the groups permission")
        .await?;

    permissions.unset_permission(&ben_id, GROUPS_PERMISSION);
    send_message(&mut ben.bot, "voicechat:set_group", &join_group).await?;
    next_message(&mut ben.bot, "voicechat:joined_group").await?;
    anna.expect(&ben, Some(GROUP_SOUND), "in the same group")
        .await?;

    permissions.set_permission(anna_id, SPEAK_PERMISSION, false);
    anna.expect_soon(&ben, None, "without the speak permission")
        .await?;
    anna.expect_notice("message.voicechat.no_speak_permission")
        .await?;
    permissions.unset_permission(&anna_id, SPEAK_PERMISSION);
    anna.expect_soon(&ben, Some(GROUP_SOUND), "allowed to speak again")
        .await?;

    permissions.set_permission(ben_id, LISTEN_PERMISSION, false);
    anna.expect_soon(&ben, None, "without the listen permission")
        .await?;
    ben.expect_notice("message.voicechat.no_listen_permission")
        .await?;
    permissions.unset_permission(&ben_id, LISTEN_PERMISSION);

    drop(ben);
    let removed = next_message(&mut anna.bot, "voicechat:remove_state").await?;
    if removed != ben_id.as_bytes() {
        return Err("voice_chat: the wrong player was removed".to_string());
    }

    let mut without_mod = HeadlessBot::connect_and_join(addr, "NoVoiceMod").await?;
    expect_kick(&mut without_mod, "requires the mod Simple Voice Chat").await?;

    for _ in 0..200 {
        // The server may already have closed the connection.
        if send_message(&mut anna.bot, "voicechat:update_state", &[1])
            .await
            .is_err()
        {
            break;
        }
    }
    expect_kick(&mut anna.bot, "packet").await?;
    Ok(())
}
