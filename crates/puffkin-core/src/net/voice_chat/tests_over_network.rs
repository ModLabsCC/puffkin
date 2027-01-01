//! Players who talk over real sockets, on one or several servers.

use std::{
    collections::{HashMap, HashSet},
    error::Error,
    net::SocketAddr,
    sync::Arc,
    time::{Duration, Instant},
};

use aws_lc_rs::{
    aead::{AES_128_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey},
    rand,
};
use puffkin_data::dimension::Dimension;
use puffkin_protocol::{
    MultiVersionJavaPacket, VarInt,
    java::{
        client::play::CCustomPayload, client::play::CKeepAlive, packet_decoder::TCPNetworkDecoder,
    },
    ser::{NetworkReadExt, NetworkReadSliceExt, NetworkWriteExt},
    voice_chat::GroupType,
};
use puffkin_util::{
    permission::{Permission, PermissionDefault},
    version::JavaMinecraftVersion,
};
use tempfile::TempDir;
use tokio::{
    io::{BufReader, DuplexStream},
    net::UdpSocket,
    time::timeout,
};
use uuid::Uuid;

use super::{
    Channel, ChannelRole, GROUPS_PERMISSION, LISTEN_PERMISSION, SPEAK_PERMISSION, VoiceChat,
    registry::Group,
};
use crate::{
    content::Content,
    entity::player::Player,
    server::Server,
    test_support::{java_player, read_java_packets_through_marker, server_with, wait_until},
};

type TestResult<T = ()> = Result<T, Box<dyn Error>>;

const VERSION: JavaMinecraftVersion = JavaMinecraftVersion::V_26_4;
const PLUGIN: &str = "arena";
const SECRET: &str = "a long random text, the same on all servers";
const LOOPBACK: SocketAddr = SocketAddr::V4(std::net::SocketAddrV4::new(
    std::net::Ipv4Addr::LOCALHOST,
    0,
));
const WAIT: Duration = Duration::from_secs(10);

const TEAM: ChannelRole = ChannelRole {
    speaks: true,
    listens: true,
    is_private: false,
    is_shared: true,
    shown_as: None,
};

fn team() -> Channel {
    Channel {
        owner: PLUGIN.to_owned(),
        name: "team:red".to_owned(),
    }
}

fn shown_team() -> ChannelRole {
    ChannelRole {
        shown_as: Some("Team Red".to_owned()),
        ..TEAM
    }
}

struct TestServer {
    server: Arc<Server>,
    _folder: TempDir,
}

impl TestServer {
    /// Starts a server that shares channels if it gets a secret.
    async fn start(secret: Option<&str>, others: &[SocketAddr]) -> TestResult<Self> {
        let folder = tempfile::tempdir()?;
        let server = server_with(&folder, Content::EMPTY, |config| {
            let config = &mut config.networking.voice_chat;
            config.address = Some(LOOPBACK);
            config.shared.enabled = secret.is_some();
            config.shared.secret = secret.unwrap_or_default().to_owned();
            config.shared.address = LOOPBACK;
            config.shared.servers = others.iter().map(ToString::to_string).collect();
        })
        .await?;
        for node in [SPEAK_PERMISSION, LISTEN_PERMISSION, GROUPS_PERMISSION] {
            let permission = Permission::new(node, "", PermissionDefault::Allow);
            server.permission_manager.register_permission(permission)?;
        }
        VoiceChat::start(&server, LOOPBACK);
        Ok(Self {
            server,
            _folder: folder,
        })
    }

    fn voice(&self) -> &VoiceChat {
        self.server.voice_chat.get().unwrap()
    }

    /// Where the other servers reach it.
    fn address(&self) -> TestResult<SocketAddr> {
        let shared = self.voice().shared.as_ref().ok_or("nothing is shared")?;
        Ok(shared.socket.local_addr()?)
    }

    fn join(&self, client: &TestClient, role: ChannelRole) {
        self.voice().join_channel(&team(), client.id(), role);
    }

    /// The names of everyone in the team, and of those who speak.
    fn members(&self) -> (Vec<String>, Vec<String>) {
        let mut members = self.voice().all_channel_members(&team(), true);
        members.sort_by(|left, right| left.name.cmp(&right.name));
        let speakers = members.iter().filter(|member| member.is_speaking);
        let speakers = speakers.map(|member| member.name.clone()).collect();
        let names = members.into_iter().map(|member| member.name).collect();
        (names, speakers)
    }

    /// Waits until this server knows everyone in the team, and where somebody listens.
    async fn meet(&self, names: &[&str], listeners: usize) -> TestResult {
        let shared = self.voice().shared.as_ref().ok_or("nothing is shared")?;
        let number = self.voice().registry().number(&team()).ok_or("no number")?;
        let listening = || shared.peers().listening(&[number], Instant::now()).len();
        wait_until(WAIT, || {
            self.members().0 == names && listening() == listeners
        })
        .await?;
        Ok(())
    }

    async fn stop(self) {
        self.server.stop();
        self.server.shutdown().await;
    }
}

/// What the mod knows about a player.
#[derive(Clone, Debug, PartialEq, Eq)]
struct State {
    name: String,
    disconnected: bool,
    group: Option<Uuid>,
}

#[derive(Debug, PartialEq, Eq)]
struct Sound {
    from: Uuid,
    sequence: i64,
    audio: Vec<u8>,
}

/// A player with the mod.
struct TestClient {
    player: Arc<Player>,
    messages: TCPNetworkDecoder<BufReader<DuplexStream>>,
    voice: UdpSocket,
    key: LessSafeKey,
    sequence: i64,
    states: HashMap<Uuid, State>,
    groups: HashMap<Uuid, String>,
    group: Option<Uuid>,
    /// Everyone about whom the mod had to forget something.
    forgotten: Vec<Uuid>,
}

impl TestClient {
    async fn join(server: &TestServer, name: &str, id: Uuid) -> TestResult<Self> {
        let world = server
            .server
            .get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, peer) = java_player(&server.server, &world, id, name)?;
        let voice_chat = server.voice();
        voice_chat.player_joined(&player);
        voice_chat.connect(&server.server, &player);
        let secret = voice_chat.registry().secret(id).ok_or("no secret")?;
        let voice = UdpSocket::bind(LOOPBACK).await?;
        voice.connect((LOOPBACK.ip(), voice_chat.port)).await?;
        let key = UnboundKey::new(&AES_128_GCM, secret.as_bytes())?;
        let client = Self {
            player,
            messages: TCPNetworkDecoder::new(BufReader::new(peer)),
            voice,
            key: LessSafeKey::new(key),
            sequence: 0,
            states: HashMap::new(),
            groups: HashMap::new(),
            group: None,
            forgotten: Vec::new(),
        };
        let authenticate = [&[5][..], id.as_bytes(), secret.as_bytes()].concat();
        client.send(&authenticate).await?;
        assert_eq!(client.receive().await?, [6]);
        client.wait_for_server().await?;
        Ok(client)
    }

    /// Waits until the server has handled everything it got.
    async fn wait_for_server(&self) -> TestResult {
        self.send(&[9]).await?;
        while self.receive().await? != [10] {}
        Ok(())
    }

    fn id(&self) -> Uuid {
        self.player.gameprofile.id
    }

    async fn send(&self, data: &[u8]) -> TestResult {
        let (mut nonce, mut data) = ([0; NONCE_LEN], data.to_vec());
        rand::fill(&mut nonce)?;
        let key = Nonce::assume_unique_for_key(nonce);
        let tag = (self.key).seal_in_place_separate_tag(key, Aad::empty(), &mut data)?;
        let sealed = [&nonce, &data[..], tag.as_ref()].concat();
        let mut datagram = vec![0xFF];
        datagram.write_uuid(&self.id())?;
        datagram.write_var_int(&VarInt(sealed.len() as i32))?;
        datagram.extend(sealed);
        self.voice.send(&datagram).await?;
        Ok(())
    }

    async fn receive(&self) -> TestResult<Vec<u8>> {
        let mut buffer = vec![0; 2048];
        let length = timeout(WAIT, self.voice.recv(&mut buffer)).await??;
        let mut data = &buffer[1..length];
        data.get_var_int()?;
        let (nonce, sealed) = data.split_first_chunk().ok_or("too short")?;
        let (nonce, mut sealed) = (Nonce::assume_unique_for_key(*nonce), sealed.to_vec());
        Ok(self
            .key
            .open_in_place(nonce, Aad::empty(), &mut sealed)?
            .to_vec())
    }

    async fn say(&mut self, audio: &[u8]) -> TestResult {
        let mut packet = vec![1];
        packet.write_var_int(&VarInt(audio.len() as i32))?;
        packet.extend(audio);
        packet.write_i64(self.sequence)?;
        packet.write_bool(false)?;
        self.sequence += 1;
        self.send(&packet).await
    }

    /// The next sound without a position.
    async fn hear(&self) -> TestResult<Sound> {
        loop {
            let packet = self.receive().await?;
            let Some((3, mut data)) = packet.split_first() else {
                continue;
            };
            let (channel, from) = (data.get_uuid()?, data.get_uuid()?);
            assert_eq!(channel, from);
            let length = data.get_var_int()?.0 as usize;
            let audio = data.read_slice_borrowed(length)?.to_vec();
            let sequence = data.get_i64()?;
            return Ok(Sound {
                from,
                sequence,
                audio,
            });
        }
    }

    /// Takes every message of the server.
    async fn read(&mut self) -> TestResult {
        const MARKER: i64 = 73;
        let client = self.player.client.java().ok_or("not a Java client")?;
        assert!(client.try_send_packet(&CKeepAlive::new(MARKER)));
        let packets = read_java_packets_through_marker(&mut self.messages, VERSION, MARKER);
        for packet in packets.await? {
            if packet.id == CCustomPayload::to_id(VERSION) {
                let mut data = &packet.payload[..];
                let channel = data.get_str_bounded_borrowed(100)?;
                self.apply(channel, data)?;
            }
        }
        Ok(())
    }

    fn apply(&mut self, channel: &str, mut data: &[u8]) -> TestResult {
        match channel {
            "voicechat:state" => self.add_state(&mut data)?,
            "voicechat:states" => {
                for _ in 0..data.get_i32()? {
                    self.add_state(&mut data)?;
                }
            }
            "voicechat:remove_state" => {
                let id = data.get_uuid()?;
                self.states.remove(&id);
                self.forgotten.push(id);
            }
            "voicechat:add_group" => {
                let id = data.get_uuid()?;
                let name = data.get_str_bounded_borrowed(100)?;
                self.groups.insert(id, name.to_owned());
            }
            "voicechat:remove_group" => {
                self.groups.remove(&data.get_uuid()?);
            }
            "voicechat:joined_group" => self.group = data.get_option(NetworkReadExt::get_uuid)?,
            _ => {}
        }
        Ok(())
    }

    fn add_state(&mut self, data: &mut &[u8]) -> TestResult {
        data.get_bool()?;
        let disconnected = data.get_bool()?;
        let id = data.get_uuid()?;
        let name = data.get_str_bounded_borrowed(16)?.to_owned();
        let group = data.get_option(NetworkReadExt::get_uuid)?;
        self.states.insert(
            id,
            State {
                name,
                disconnected,
                group,
            },
        );
        Ok(())
    }

    /// The group that the mod shows, with the names of its members.
    async fn shown_group(&mut self) -> TestResult<Option<(String, Vec<String>)>> {
        self.read().await?;
        let Some(group) = self.group else {
            return Ok(None);
        };
        let name = self.groups.get(&group).ok_or("the group is gone")?.clone();
        let members = self
            .states
            .values()
            .filter(|state| state.group == Some(group));
        let mut members: Vec<_> = members.map(|state| state.name.clone()).collect();
        members.sort();
        Ok(Some((name, members)))
    }
}

fn shown(name: &str, members: &[&str]) -> (String, Vec<String>) {
    let members = members.iter().map(ToString::to_string).collect();
    (name.to_owned(), members)
}

/// A relay as in the documentation. It has no secret.
async fn relay(socket: UdpSocket) -> TestResult {
    const HELLO: u8 = 0;
    const VOICE: u8 = 2;
    let mut servers: HashMap<SocketAddr, HashSet<u64>> = HashMap::new();
    let mut buffer = vec![0; 65536];
    loop {
        let (length, from) = socket.recv_from(&mut buffer).await?;
        let mut data = &buffer[4..length];
        let kind = data.get_u8()?;
        data.read_slice_borrowed(16)?;
        let count = data.get_u8()?;
        let channels = (0..count).map(|_| data.get_u64());
        let channels = channels.collect::<Result<HashSet<_>, _>>()?;
        if kind == HELLO {
            servers.entry(from).or_default().extend(&channels);
        }
        for (address, wanted) in &servers {
            if *address != from && (kind != VOICE || !wanted.is_disjoint(&channels)) {
                socket.send_to(&buffer[..length], address).await?;
            }
        }
    }
}

/// Anna on one server and Ben on the other are in a team.
async fn talk(first: TestServer, second: TestServer) -> TestResult {
    let mut anna = TestClient::join(&first, "Anna", Uuid::new_v4()).await?;
    let mut ben = TestClient::join(&second, "Ben", Uuid::new_v4()).await?;
    let (server, id) = (&first, anna.id());
    let only_here = ChannelRole {
        is_shared: false,
        ..TEAM
    };
    second.join(&ben, TEAM);
    second.meet(&["Ben"], 0).await?;
    // The same name does not matter if a channel is not shared.
    server.join(&anna, only_here);
    anna.say(b"not shared").await?;
    anna.wait_for_server().await?;
    server.join(&anna, TEAM);
    first.meet(&["Anna", "Ben"], 1).await?;
    second.meet(&["Anna", "Ben"], 1).await?;

    let allow = async |is_allowed| {
        let permissions = &server.server.permission_manager;
        permissions.set_permission(id, SPEAK_PERMISSION, is_allowed);
        let registry = || server.voice().registry();
        wait_until(WAIT, || registry().permissions(id).speak == is_allowed).await
    };
    allow(false).await?;
    anna.say(b"no permission").await?;
    anna.wait_for_server().await?;
    allow(true).await?;
    server.voice().set_muted("guard", id, true);
    anna.say(b"muted").await?;
    anna.wait_for_server().await?;
    server.voice().set_muted("guard", id, false);
    anna.say(b"hello").await?;
    let sound = ben.hear().await?;
    assert_eq!((sound.from, &sound.audio[..]), (id, &b"hello"[..]));
    wait_until(WAIT, || second.members().1 == ["Anna"]).await?;
    anna.say(&[]).await?;
    assert_eq!(ben.hear().await?.audio, b"");
    wait_until(WAIT, || second.members().1.is_empty()).await?;

    // His mod has to know her name, so that he can change her volume.
    ben.read().await?;
    assert_eq!(ben.states[&id].name, "Anna");
    assert_eq!(ben.states[&id].group, None);
    ben.say(b"hi").await?;
    assert_eq!(anna.hear().await?.audio, b"hi");

    first.voice().leave_channel(&team(), id);
    second.meet(&["Ben"], 0).await?;
    ben.read().await?;
    assert!(!ben.states.contains_key(&id));
    first.stop().await;
    second.stop().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_shared_channel_reaches_another_server() -> TestResult {
    let first = TestServer::start(Some(SECRET), &[]).await?;
    let second = TestServer::start(Some(SECRET), &[first.address()?]).await?;
    talk(first, second).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_relay_without_the_secret_passes_voices_on() -> TestResult {
    let socket = UdpSocket::bind(LOOPBACK).await?;
    let address = socket.local_addr()?;
    let relay = tokio::spawn(async move {
        let _ = relay(socket).await;
    });
    let first = TestServer::start(Some(SECRET), &[address]).await?;
    let second = TestServer::start(Some(SECRET), &[address]).await?;
    talk(first, second).await?;
    relay.abort();
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nobody_is_heard_twice_while_they_change_the_server() -> TestResult {
    let first = TestServer::start(Some(SECRET), &[]).await?;
    let second = TestServer::start(Some(SECRET), &[first.address()?]).await?;
    let id = Uuid::new_v4();
    let mut anna = TestClient::join(&first, "Anna", id).await?;
    let mut cara = TestClient::join(&first, "Cara", Uuid::new_v4()).await?;
    first.join(&anna, shown_team());
    first.join(&cara, shown_team());
    second.meet(&["Anna", "Cara"], 1).await?;
    for audio in [b"1", b"2", b"3"] {
        anna.say(audio).await?;
    }
    let group = Some(shown("Team Red", &["Anna", "Cara"]));
    for sequence in 0..3 {
        assert_eq!(cara.hear().await?.sequence, sequence);
    }
    assert_eq!(cara.shown_group().await?, group);

    // She is on both servers, but another server cannot speak for somebody who is here.
    let mut new = TestClient::join(&second, "Anna", id).await?;
    second.join(&new, shown_team());
    second.meet(&["Anna", "Cara"], 1).await?;
    wait_until(WAIT, || first.members().0.len() == 2).await?;
    new.say(b"too early").await?;
    new.wait_for_server().await?;
    anna.say(b"4").await?;
    assert_eq!(cara.hear().await?.audio, b"4");

    first.voice().player_left(&anna.player);
    assert_eq!(cara.shown_group().await?, group);
    // The mod begins to count at zero again.
    assert_eq!(new.sequence, 1);
    let heard = loop {
        new.say(b"5").await?;
        let sound = timeout(Duration::from_millis(50), cara.hear()).await;
        if let Ok(sound) = sound {
            break sound?;
        }
    };
    assert_eq!((heard.sequence, &heard.audio[..]), (4, &b"5"[..]));
    new.say(b"6").await?;
    assert_eq!(cara.hear().await?.sequence, 5);
    cara.say(b"welcome").await?;
    assert_eq!(new.hear().await?.audio, b"welcome");

    assert_eq!(cara.shown_group().await?, group);
    assert_eq!(new.shown_group().await?, group);
    assert!(!cara.forgotten.contains(&id));
    first.stop().await;
    second.stop().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn another_secret_keeps_servers_apart() -> TestResult {
    let first = TestServer::start(Some(SECRET), &[]).await?;
    let stranger = "another long random text of a stranger";
    let second = TestServer::start(Some(stranger), &[first.address()?]).await?;
    let third = TestServer::start(Some(SECRET), &[first.address()?]).await?;
    let mut anna = TestClient::join(&first, "Anna", Uuid::new_v4()).await?;
    let ben = TestClient::join(&second, "Ben", Uuid::new_v4()).await?;
    let cara = TestClient::join(&third, "Cara", Uuid::new_v4()).await?;
    first.join(&anna, TEAM);
    second.join(&ben, TEAM);
    third.join(&cara, TEAM);
    first.meet(&["Anna", "Cara"], 1).await?;
    anna.say(b"hello").await?;
    assert_eq!(cara.hear().await?.audio, b"hello");
    ben.wait_for_server().await?;
    assert_eq!(second.members().0, ["Ben"]);
    for server in [first, second, third] {
        server.stop().await;
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_mod_shows_a_channel_until_a_player_chooses_a_group() -> TestResult {
    let server = TestServer::start(None, &[]).await?;
    let mut anna = TestClient::join(&server, "Anna", Uuid::new_v4()).await?;
    let mut ben = TestClient::join(&server, "Ben", Uuid::new_v4()).await?;
    let mut cara = TestClient::join(&server, "Cara", Uuid::new_v4()).await?;
    server.join(&anna, shown_team());
    server.join(&ben, shown_team());
    server.join(&cara, TEAM);
    let team = Some(shown("Team Red", &["Anna", "Ben", "Cara"]));
    assert_eq!(anna.shown_group().await?, team);
    assert_eq!(ben.shown_group().await?, team);
    // Cara is in it, but her plugin does not show it to her.
    assert_eq!(cara.shown_group().await?, None);
    assert!(cara.states.values().all(|state| state.group.is_none()));

    let voice = server.voice();
    voice.leave_group(&ben.player);
    assert_eq!(ben.shown_group().await?, team, "nobody can leave a channel");
    let group = Group {
        id: Uuid::new_v4(),
        name: "Miners".to_owned(),
        password: None,
        kind: GroupType::Normal,
    };
    let id = group.id;
    voice.create_group(&ben.player, group);
    assert_eq!(ben.shown_group().await?, Some(shown("Miners", &["Ben"])));
    assert_eq!(anna.shown_group().await?, team, "he still hears the team");
    cara.read().await?;
    assert_eq!(cara.states[&ben.id()].group, Some(id));
    anna.say(b"hello").await?;
    assert_eq!(ben.hear().await?.audio, b"hello");

    voice.leave_group(&ben.player);
    assert_eq!(ben.shown_group().await?, team);
    assert_eq!(ben.groups.len(), 1);
    voice.leave_channel(&self::team(), cara.id());
    let members = Some(shown("Team Red", &["Anna", "Ben"]));
    assert_eq!(anna.shown_group().await?, members);
    voice.player_left(&ben.player);
    assert_eq!(
        anna.shown_group().await?,
        Some(shown("Team Red", &["Anna"]))
    );
    voice.forget_plugin(PLUGIN);
    assert_eq!(anna.shown_group().await?, None);
    assert!(anna.groups.is_empty());
    assert!(anna.states.values().all(|state| state.group.is_none()));
    server.stop().await;
    Ok(())
}
