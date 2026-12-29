use puffkin_config::{AdvancedConfiguration, BasicConfiguration};
use puffkin_core::command::CommandSender;
use puffkin_core::command::errors::command_syntax_error::CommandSyntaxError;
use puffkin_core::data::VanillaData;
use puffkin_core::entity::player::{CustomScoreboard, Player, sidebar::Sidebar};
use puffkin_core::net::java::JavaClient;
use puffkin_core::net::java::pending::PendingConnection;
use puffkin_core::net::{ClientPlatform, GameProfile, PacketRateLimiter, PlayerConfig};
use puffkin_core::server::Server;
use puffkin_core::world::World;
use puffkin_core::world::scoreboard::{
    CollisionRule, NameTagVisibility, Scoreboard, ScoreboardObjective, Team,
};
use puffkin_data::packet::CURRENT_MC_VERSION;
use puffkin_data::scoreboard::ScoreboardDisplaySlot;
use puffkin_data::translation;
use puffkin_protocol::java::client::play::{
    CDisplayObjective, CResetScore, CSetPlayerTeam, CUpdateObjectives, CUpdateScore, Mode,
    RenderType, TeamMethod,
};
use puffkin_protocol::java::packet_decoder::TCPNetworkDecoder;
use puffkin_protocol::packet::MultiVersionJavaPacket;
use puffkin_protocol::ser::NetworkReadExt;
use puffkin_protocol::{ConnectionState, NumberFormat, RawPacket};
use puffkin_util::GameMode;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
use puffkin_util::text::TextComponent;
use puffkin_util::text::color::NamedColor;
use puffkin_world::chunk::ChunkData;
use puffkin_world::world_info::data_files::WeatherData;
use rustc_hash::{FxHashMap, FxHashSet};
use std::cmp::Reverse;
use std::collections::BTreeSet;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, MutexGuard};
use std::time::Duration;
use tokio::io::DuplexStream;
use uuid::Uuid;

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// Ends a read of everything queued so far. No real packet has this id.
const MARKER: i32 = i32::MAX;

/// A server with an overworld and a nether.
async fn server(folder: &tempfile::TempDir) -> Result<Arc<Server>, Box<dyn std::error::Error>> {
    let basic = BasicConfiguration {
        default_level_name: folder.path().to_string_lossy().into_owned(),
        allow_end: false,
        ..Default::default()
    };
    let mut advanced = AdvancedConfiguration::default();
    advanced.networking.bedrock.online_mode = false;
    Ok(Server::new(
        basic,
        advanced,
        VanillaData::default(),
        Vec::new(),
        puffkin_content::CONTENT,
    )
    .await?)
}

async fn shutdown(server: &Server) {
    for world in server.worlds.load().iter() {
        world.level.shutdown().await;
    }
}

fn scoreboard(world: &World) -> MutexGuard<'_, Scoreboard> {
    world
        .scoreboard
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Runs a command as the console from `world`, like `/execute in` does.
fn run(server: &Arc<Server>, world: &Arc<World>, input: &str) -> Result<i32, CommandSyntaxError> {
    let source = CommandSender::Console
        .into_source(server)
        .with_world(world.clone());
    server
        .command_dispatcher
        .load()
        .execute_input(input, &source)
}

fn objective(name: &str) -> ScoreboardObjective {
    ScoreboardObjective::new(
        name,
        TextComponent::text(name.to_string()),
        RenderType::Integer,
        None,
        "dummy",
    )
}

fn team(name: &str, players: &[&str]) -> Team {
    Team {
        name: name.to_string(),
        display_name: TextComponent::text(name.to_string()),
        options: 0,
        nametag_visibility: NameTagVisibility::Always,
        death_message_visibility: NameTagVisibility::Always,
        collision_rule: CollisionRule::Always,
        color: Some(NamedColor::White),
        player_prefix: TextComponent::empty(),
        player_suffix: TextComponent::empty(),
        players: players.iter().map(ToString::to_string).collect(),
    }
}

/// A Java player `player<id>` that joined a world, and what its client receives.
struct Client {
    player: Arc<Player>,
    packets: TCPNetworkDecoder<DuplexStream>,
}

impl Client {
    fn join(server: &Arc<Server>, world: &Arc<World>, id: u8) -> Result<Self, String> {
        let client = Self::admit(server, world, id)?;
        server.initialize_scoreboard(&client.player);
        Ok(client)
    }

    fn admit(server: &Arc<Server>, world: &Arc<World>, id: u8) -> Result<Self, String> {
        let (transport, peer) = tokio::io::duplex(1 << 16);
        let (read, write) = tokio::io::split(transport);
        let pending = PendingConnection::from_transport(
            Box::new(read),
            Box::new(write),
            SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
            id.into(),
            PacketRateLimiter::new(false, 0.0, 0.0),
            Arc::downgrade(server),
        );
        let profile = GameProfile {
            id: Uuid::from_u128(id.into()),
            name: format!("player{id}"),
            properties: arc_swap::ArcSwap::default(),
            profile_actions: None,
        };
        let mut client =
            JavaClient::from_pending(pending, profile.clone(), PlayerConfig::default());
        client.connection_state.store(ConnectionState::Play);
        client.start_outgoing_packet_task();
        let player = Arc::new(Player::new(
            Arc::new(ClientPlatform::Java(client)),
            profile,
            PlayerConfig::default(),
            world,
            GameMode::Survival,
        ));
        if !server.admit_player(world, &player) {
            return Err("the server did not admit the player".to_string());
        }
        Ok(Self {
            player,
            packets: TCPNetworkDecoder::new(peer),
        })
    }

    /// The packets queued for the client since the last call.
    async fn received(&mut self) -> Result<Vec<RawPacket>, Box<dyn std::error::Error>> {
        let java = self.player.client.java().ok_or("a Java client")?;
        assert!(java.try_enqueue_raw_packet_direct(MARKER, &[]));
        java.flush_channel();
        let mut packets = Vec::new();
        loop {
            let next = self.packets.get_raw_packet();
            let packet = tokio::time::timeout(Duration::from_secs(10), next).await??;
            if packet.id == MARKER {
                return Ok(packets);
            }
            packets.push(packet);
        }
    }

    /// The teams the client was told about since the last call: the name and the method.
    async fn team_changes(&mut self) -> Result<Vec<(String, u8)>, Box<dyn std::error::Error>> {
        let mut changes = Vec::new();
        for packet in self.received().await? {
            if packet.id == CSetPlayerTeam::to_id(CURRENT_MC_VERSION) {
                let mut payload = &packet.payload[..];
                changes.push((payload.get_str()?.into(), payload.get_u8()?));
            }
        }
        Ok(changes)
    }

    /// The payloads of one kind of packet that a command sends to the client.
    async fn payloads_after(
        &mut self,
        server: &Arc<Server>,
        input: &str,
        id: i32,
    ) -> Result<Vec<Vec<u8>>, Box<dyn std::error::Error>> {
        let world = server.worlds.load()[0].clone();
        run(server, &world, input).map_err(|error| error.message.get_text())?;
        let mut packets = self.received().await?;
        packets.retain(|packet| packet.id == id);
        Ok(packets
            .iter()
            .map(|packet| packet.payload.to_vec())
            .collect())
    }
}

/// The objectives and teams a vanilla client holds, from the packets it got. A second
/// objective of a name makes the client throw and disconnect, and it drops a change to an
/// objective or a team it does not know.
#[derive(Default)]
struct ClientScoreboard {
    objectives: FxHashSet<String>,
    teams: FxHashSet<String>,
}

impl ClientScoreboard {
    fn apply(&mut self, packets: &[RawPacket]) -> TestResult {
        const ADD_OBJECTIVE: u8 = Mode::Add as u8;
        const REMOVE_OBJECTIVE: u8 = Mode::Remove as u8;
        const CREATE_TEAM: u8 = TeamMethod::Create as u8;
        const REMOVE_TEAM: u8 = TeamMethod::Remove as u8;
        for packet in packets {
            let mut payload = &packet.payload[..];
            let conflict = if packet.id == CUpdateObjectives::to_id(CURRENT_MC_VERSION) {
                let name = payload.get_str()?.into_string();
                match payload.get_u8()? {
                    ADD_OBJECTIVE => !self.objectives.insert(name.clone()),
                    REMOVE_OBJECTIVE => !self.objectives.remove(&name),
                    _ => !self.objectives.contains(&name),
                }
                .then(|| format!("objective {name}"))
            } else if packet.id == CSetPlayerTeam::to_id(CURRENT_MC_VERSION) {
                let name = payload.get_str()?.into_string();
                match payload.get_u8()? {
                    CREATE_TEAM => !self.teams.insert(name.clone()),
                    REMOVE_TEAM => !self.teams.remove(&name),
                    _ => !self.teams.contains(&name),
                }
                .then(|| format!("team {name}"))
            } else if packet.id == CUpdateScore::to_id(CURRENT_MC_VERSION) {
                payload.get_str()?;
                let name = payload.get_str()?.into_string();
                (!self.objectives.contains(&name)).then(|| format!("score of objective {name}"))
            } else {
                None
            };
            if let Some(conflict) = conflict {
                return Err(format!("the client does not fit a packet for {conflict}").into());
            }
        }
        Ok(())
    }
}

#[tokio::test]
async fn scoreboard_snapshot_precedes_live_updates_during_login() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let worlds = server.worlds.load();
    let [overworld, nether] = &worlds[..] else {
        return Err("an overworld and a nether".into());
    };
    let mut client = Client::admit(&server, overworld, 1)?;

    scoreboard(nether).add_team(nether, team("red", &[]));
    assert!(client.team_changes().await?.is_empty());

    server.initialize_scoreboard(&client.player);
    scoreboard(nether).add_player_to_team(nether, "red", "player1".to_string());
    assert_eq!(
        client.team_changes().await?,
        [
            ("red".to_string(), TeamMethod::Create as u8),
            ("red".to_string(), TeamMethod::AddPlayers as u8),
        ]
    );
    shutdown(&server).await;
    Ok(())
}

#[tokio::test]
async fn a_restart_keeps_the_scoreboard_boss_bars_and_weather() -> TestResult {
    const PLAYER: Uuid = Uuid::from_u128(1);
    let folder = tempfile::tempdir()?;
    let stopped = server(&folder).await?;
    let overworld = stopped.worlds.load()[0].clone();
    for input in [
        "scoreboard objectives add kills dummy",
        "scoreboard objectives setdisplay sidebar kills",
        "scoreboard players set player1 kills 7",
        "team add red",
        "team modify red color red",
        "team join red player1",
        "bossbar add event \"Event\"",
        "bossbar set event value 25",
        "weather thunder 5000",
    ] {
        run(&stopped, &overworld, input).map_err(|error| error.message.get_text())?;
    }
    stopped
        .bossbars
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .set_players(&stopped, "minecraft:event".to_string(), vec![PLAYER])?;
    stopped.shutdown().await;

    let server = server(&folder).await?;
    let worlds = server.worlds.load();
    let [overworld, nether] = &worlds[..] else {
        return Err("an overworld and a nether".into());
    };

    let scoreboard = scoreboard(overworld).clone();
    assert_eq!(scoreboard.get_score_value("player1", "kills"), Some(7));
    assert_eq!(
        scoreboard.get_display_objective(ScoreboardDisplaySlot::Sidebar),
        Some("kills")
    );
    let team = scoreboard.get_entity_team("player1").ok_or("a team")?;
    assert_eq!(
        (team.name.as_str(), team.color),
        ("red", Some(NamedColor::Red))
    );

    let bossbars = server
        .bossbars
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    let bars = bossbars.get_player_bars(&PLAYER).ok_or("a boss bar")?;
    assert_eq!(bars[0].title, TextComponent::text("Event"));
    assert_eq!(bars[0].health, 0.25);

    let (weather, levels) = {
        let weather = overworld
            .weather
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (
            weather.to_data(),
            (weather.rain_level, weather.thunder_level),
        )
    };
    let saved = WeatherData {
        clear_weather_time: 0,
        rain_time: 5000,
        thunder_time: 5000,
        raining: true,
        thundering: true,
    };
    assert_eq!(weather, saved);
    // Joining players see the full storm at once.
    assert_eq!(levels, (1.0, 1.0));
    assert!(!nether.is_raining());
    server.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn a_team_made_in_the_overworld_holds_its_player_in_the_nether() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let worlds = server.worlds.load();
    let [overworld, nether] = &worlds[..] else {
        return Err("an overworld and a nether".into());
    };
    let traveller = Client::join(&server, overworld, 1)?;
    let mut watcher = Client::join(&server, nether, 2)?;
    watcher.team_changes().await?;

    for input in [
        "team add red",
        "team modify red color red",
        "team join red player1",
    ] {
        run(&server, overworld, input).map_err(|error| error.message.get_text())?;
    }
    // A player in the nether learns the team too, so it shows player1 in red.
    let red = |method: TeamMethod| ("red".to_string(), method as u8);
    assert_eq!(
        watcher.team_changes().await?,
        [
            red(TeamMethod::Create),
            red(TeamMethod::Update),
            red(TeamMethod::AddPlayers),
        ]
    );

    travel_to_nether(&traveller.player, nether).await;
    let team = traveller
        .player
        .get_team()
        .ok_or("player1 has no team in the nether")?;
    assert_eq!(
        (team.name.as_str(), team.color),
        ("red", Some(NamedColor::Red))
    );
    shutdown(&server).await;
    Ok(())
}

async fn travel_to_nether(player: &Arc<Player>, nether: &Arc<World>) {
    let position = Vector3::new(0.5, 100.0, 0.5);
    let chunk = BlockPos::floored_v(position).chunk_position();
    nether
        .level
        .loaded_chunks
        .insert(chunk, ChunkData::empty_sync(chunk.x, chunk.y));
    player
        .teleport_world(nether.clone(), position, None, None)
        .await;
    assert!(Arc::ptr_eq(&player.world(), nether));
}

#[tokio::test]
async fn packets_after_a_change_of_world_fit_what_the_client_holds() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let worlds = server.worlds.load();
    let [overworld, nether] = &worlds[..] else {
        return Err("an overworld and a nether".into());
    };
    let mut traveller = Client::join(&server, overworld, 1)?;
    scoreboard(overworld).add_objective(overworld, objective("kills"));
    scoreboard(overworld).add_team(overworld, team("red", &["player1"]));
    scoreboard(nether).add_team(nether, team("blue", &[]));
    let mut client = ClientScoreboard::default();
    client.apply(&traveller.received().await?)?;

    travel_to_nether(&traveller.player, nether).await;
    // As in vanilla, a change of world sends no scoreboard packet.
    let ids = [
        CUpdateObjectives::to_id(CURRENT_MC_VERSION),
        CDisplayObjective::to_id(CURRENT_MC_VERSION),
        CUpdateScore::to_id(CURRENT_MC_VERSION),
        CResetScore::to_id(CURRENT_MC_VERSION),
        CSetPlayerTeam::to_id(CURRENT_MC_VERSION),
    ];
    let on_change = traveller.received().await?;
    assert!(!on_change.iter().any(|packet| ids.contains(&packet.id)));

    scoreboard(nether).add_objective(nether, objective("kills"));
    scoreboard(nether).add_player_to_team(nether, "blue", "player1".to_string());
    scoreboard(nether).set_score_value(nether, "player1", "kills", 3);
    client.apply(&traveller.received().await?)?;
    shutdown(&server).await;
    Ok(())
}

#[tokio::test]
async fn a_player_between_two_worlds_gets_the_scoreboard_packets() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let worlds = server.worlds.load();
    let [overworld, nether] = &worlds[..] else {
        return Err("an overworld and a nether".into());
    };
    let mut traveller = Client::join(&server, overworld, 1)?;
    // A change of world takes the player out of the old world's list first. A respawn in
    // another dimension unloads the old chunks before the new world's list has the player.
    let player = &traveller.player;
    overworld
        .remove_player(player, false)
        .await
        .ok_or("player1 is not in the overworld")?;
    scoreboard(nether).add_team(nether, team("red", &[]));
    let created = ("red".to_string(), TeamMethod::Create as u8);
    assert_eq!(traveller.team_changes().await?, [created]);
    shutdown(&server).await;
    Ok(())
}

#[tokio::test]
async fn scoreboard_displays_a_staged_java_slot_after_the_objective_exists() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let worlds = server.worlds.load();
    let [world, ..] = &worlds[..] else {
        return Err("an overworld".into());
    };
    let mut client = Client::admit(&server, world, 1)?;
    if let Some(CustomScoreboard::Java(board)) =
        client.player.lock_or_create_java_scoreboard().as_mut()
    {
        board.set_display_objective(
            client.player.as_ref(),
            ScoreboardDisplaySlot::Sidebar,
            Some("kills"),
        );
    }
    server.initialize_scoreboard(&client.player);
    assert!(client.received().await?.is_empty());

    if let Some(CustomScoreboard::Java(board)) =
        client.player.lock_or_create_java_scoreboard().as_mut()
    {
        board.add_objective(client.player.as_ref(), objective("kills"));
    }
    let packets = client.received().await?;
    let [objective, display] = packets.as_slice() else {
        return Err("expected objective creation followed by the sidebar assignment".into());
    };
    assert_eq!(objective.id, CUpdateObjectives::to_id(CURRENT_MC_VERSION));
    assert_eq!(display.id, CDisplayObjective::to_id(CURRENT_MC_VERSION));
    let mut payload = display.payload.as_ref();
    assert_eq!(
        payload.get_var_int()?.0,
        ScoreboardDisplaySlot::Sidebar as i32
    );
    assert_eq!(payload.get_str()?.as_ref(), "kills");
    shutdown(&server).await;
    Ok(())
}

#[tokio::test]
async fn a_plugin_scoreboard_is_isolated_from_shared_updates() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let worlds = server.worlds.load();
    let [overworld, ..] = &worlds[..] else {
        return Err("an overworld".into());
    };
    let mut private = Client::join(&server, overworld, 1)?;
    let mut shared = Client::join(&server, overworld, 2)?;
    run(&server, overworld, "scoreboard objectives add deaths dummy")
        .map_err(|error| error.message.get_text())?;
    let mut private_state = ClientScoreboard::default();
    private_state.apply(&private.received().await?)?;
    assert!(private_state.objectives.contains("deaths"));

    match private.player.lock_or_create_java_scoreboard().as_mut() {
        Some(CustomScoreboard::Java(board)) => {
            board.add_objective(private.player.as_ref(), objective("kills"));
            board.add_team(private.player.as_ref(), team("red", &[]));
        }
        _ => return Err("a plugin Java scoreboard".into()),
    }
    private_state.apply(&private.received().await?)?;
    assert!(!private_state.objectives.contains("deaths"));
    assert!(private_state.objectives.contains("kills"));
    assert!(private_state.teams.contains("red"));

    for input in [
        "execute in minecraft:the_nether run scoreboard objectives add kills dummy",
        "execute in minecraft:the_nether run scoreboard players set Steve kills 5",
        "execute in minecraft:the_nether run team add red",
    ] {
        run(&server, overworld, input).map_err(|error| error.message.get_text())?;
    }

    let packets = private.received().await?;
    private_state.apply(&packets)?;
    assert!(
        !packets
            .iter()
            .any(|packet| packet.id == CUpdateScore::to_id(CURRENT_MC_VERSION))
    );
    let mut shared_state = ClientScoreboard::default();
    shared_state.apply(&shared.received().await?)?;
    assert!(shared_state.objectives.contains("kills"));
    assert!(shared_state.teams.contains("red"));

    private.player.reset_scoreboard();
    private_state.apply(&private.received().await?)?;
    assert_eq!(private_state.objectives, shared_state.objectives);
    assert_eq!(private_state.teams, shared_state.teams);

    run(&server, overworld, "scoreboard objectives remove kills")
        .map_err(|error| error.message.get_text())?;
    private_state.apply(&private.received().await?)?;
    assert!(!private_state.objectives.contains("kills"));
    shutdown(&server).await;
    Ok(())
}

#[tokio::test]
async fn an_objective_of_another_world_cannot_be_added_again() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let worlds = server.worlds.load();
    let [overworld, nether] = &worlds[..] else {
        return Err("an overworld and a nether".into());
    };
    let add = "scoreboard objectives add kills dummy";
    run(&server, overworld, add).map_err(|error| error.message.get_text())?;
    let Err(error) = run(&server, nether, add) else {
        return Err("the nether added a second objective kills".into());
    };
    assert_eq!(
        serde_json::to_value(error.message)?["translate"],
        translation::java::COMMANDS_SCOREBOARD_OBJECTIVES_ADD_DUPLICATE
    );
    shutdown(&server).await;
    Ok(())
}

/// The expected bytes follow vanilla's `ClientboundSetObjectivePacket`.
#[tokio::test]
async fn clients_see_each_change_of_an_objective() -> TestResult {
    const HP: &[u8] = b"\x02hp\x02\x08\0\x02hp";
    const HEALTH: &[u8] = b"\x02hp\x02\x08\0\x06Health";

    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let mut client = Client::join(&server, &server.worlds.load()[0], 1)?;
    let id = CUpdateObjectives::to_id(CURRENT_MC_VERSION);
    client
        .payloads_after(&server, "scoreboard objectives add hp dummy", id)
        .await?;

    let changes: [(&str, Option<[&[u8]; 2]>); 11] = [
        ("displayname \"hp\"", None),
        ("rendertype integer", None),
        ("displayautoupdate false", None),
        ("rendertype hearts", Some([HP, b"\x01\0"])),
        ("displayname \"Health\"", Some([HEALTH, b"\x01\0"])),
        ("displayname \"Health\"", None),
        ("numberformat blank", Some([HEALTH, b"\x01\x01\0"])),
        (
            "numberformat styled {color: 'red'}",
            Some([HEALTH, b"\x01\x01\x01\x0a\x08\0\x05color\0\x03red\0"]),
        ),
        (
            "numberformat fixed \"x\"",
            Some([HEALTH, b"\x01\x01\x02\x08\0\x01x"]),
        ),
        ("numberformat", Some([HEALTH, b"\x01\0"])),
        ("displayautoupdate true", Some([HEALTH, b"\x01\0"])),
    ];
    for (change, expected) in changes {
        let input = format!("scoreboard objectives modify hp {change}");
        let expected: Vec<_> = expected.iter().map(|parts| parts.concat()).collect();
        let sent = client.payloads_after(&server, &input, id).await?;
        assert_eq!(sent, expected, "{change}");
    }
    shutdown(&server).await;
    Ok(())
}

/// The expected bytes follow vanilla's `ClientboundSetScorePacket`.
#[tokio::test]
async fn clients_see_the_name_and_number_format_of_a_score() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let mut client = Client::join(&server, &server.worlds.load()[0], 1)?;
    let id = CUpdateScore::to_id(CURRENT_MC_VERSION);
    client
        .payloads_after(&server, "scoreboard objectives add hp dummy", id)
        .await?;

    let changes: [(&str, Option<&[u8]>); 7] = [
        // Vanilla creates a missing score with the value 0.
        ("display name Alex hp", Some(b"\x04Alex\x02hp\0\0\0")),
        (
            "display name Alex hp \"A\"",
            Some(b"\x04Alex\x02hp\0\x01\x08\0\x01A\0"),
        ),
        ("display name Alex hp \"A\"", None),
        (
            "display numberformat Alex hp blank",
            Some(b"\x04Alex\x02hp\0\x01\x08\0\x01A\x01\0"),
        ),
        (
            "set Alex hp 5",
            Some(b"\x04Alex\x02hp\x05\x01\x08\0\x01A\x01\0"),
        ),
        ("display name Alex hp", Some(b"\x04Alex\x02hp\x05\0\x01\0")),
        (
            "display numberformat Alex hp",
            Some(b"\x04Alex\x02hp\x05\0\0"),
        ),
    ];
    for (change, expected) in changes {
        let input = format!("scoreboard players {change}");
        let sent = client.payloads_after(&server, &input, id).await?;
        assert_eq!(sent, expected.map(<[u8]>::to_vec).as_slice(), "{change}");
    }
    shutdown(&server).await;
    Ok(())
}

#[tokio::test]
async fn a_changed_score_takes_over_the_name_of_an_entity() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let overworld = server.worlds.load()[0].clone();
    let client = Client::join(&server, &overworld, 1)?;
    let shown = |entity: &str| {
        scoreboard(&overworld)
            .get_score(entity, "pick")
            .and_then(|score| {
                score
                    .display_name
                    .as_ref()
                    .map(|name| name.clone().get_text())
            })
    };
    let run_all = |inputs: &[&str]| {
        inputs.iter().try_for_each(|input| {
            run(&server, &overworld, input)
                .map(|_| ())
                .map_err(|error| error.message.get_text())
        })
    };

    run_all(&[
        "scoreboard objectives add pick trigger",
        "scoreboard players set player1 pick 1",
    ])?;
    assert_eq!(shown("player1"), None);
    run_all(&[
        "scoreboard objectives modify pick displayautoupdate true",
        "scoreboard players enable player1 pick",
    ])?;
    // Vanilla waits for the next change of the score.
    assert_eq!(shown("player1"), None);

    for change in [
        "scoreboard players set player1 pick 2",
        "scoreboard players add player1 pick 1",
        "scoreboard players operation player1 pick = Alex pick",
        "execute store result score player1 pick run scoreboard players get Alex pick",
        "execute as player1 run trigger pick set 4",
    ] {
        run_all(&[
            "scoreboard players display name player1 pick \"old\"",
            "scoreboard players display numberformat player1 pick blank",
            change,
        ])?;
        assert_eq!(shown("player1").as_deref(), Some("player1"), "{change}");
        let scoreboard = scoreboard(&overworld);
        let score = scoreboard.get_score("player1", "pick").ok_or(change)?;
        assert_eq!(score.number_format, Some(NumberFormat::Blank), "{change}");
        assert_eq!(score.locked, change.contains("trigger"), "{change}");
    }

    // Alex is only a name, so there is nothing to take over.
    run_all(&["scoreboard players set Alex pick 5"])?;
    assert_eq!(shown("Alex"), None);
    drop(client);
    shutdown(&server).await;
    Ok(())
}

/// What a vanilla client shows on the right of the screen.
#[derive(Default)]
struct ClientSidebar {
    shown: String,
    titles: FxHashMap<String, String>,
    /// The score and the name of a line by its objective.
    lines: BTreeSet<(String, Reverse<i32>, String)>,
    prefixes: FxHashMap<String, String>,
}

impl ClientSidebar {
    /// Returns how many packets there were.
    async fn update(&mut self, client: &mut Client) -> Result<usize, Box<dyn std::error::Error>> {
        const REMOVE_OBJECTIVE: u8 = Mode::Remove as u8;
        const CREATE_TEAM: u8 = TeamMethod::Create as u8;
        const UPDATE_TEAM: u8 = TeamMethod::Update as u8;
        let packets = client.received().await?;
        for packet in &packets {
            let mut payload = &packet.payload[..];
            if packet.id == CUpdateObjectives::to_id(CURRENT_MC_VERSION) {
                let name = payload.get_str()?.into_string();
                if payload.get_u8()? == REMOVE_OBJECTIVE {
                    self.titles.remove(&name);
                    self.lines.retain(|(objective, ..)| *objective != name);
                } else {
                    self.titles.insert(name, plain_text(&mut payload)?);
                }
            } else if packet.id == CDisplayObjective::to_id(CURRENT_MC_VERSION) {
                payload.get_var_int()?;
                self.shown = payload.get_str()?.into_string();
            } else if packet.id == CUpdateScore::to_id(CURRENT_MC_VERSION) {
                let holder = payload.get_str()?.into_string();
                let objective = payload.get_str()?.into_string();
                let score = payload.get_var_int()?.0;
                self.lines.insert((objective, Reverse(score), holder));
            } else if packet.id == CResetScore::to_id(CURRENT_MC_VERSION) {
                let holder = payload.get_str()?.into_string();
                self.lines.retain(|(.., line)| *line != holder);
            } else if packet.id == CSetPlayerTeam::to_id(CURRENT_MC_VERSION) {
                let team = payload.get_str()?.into_string();
                let method = payload.get_u8()?;
                if matches!(method, CREATE_TEAM | UPDATE_TEAM) {
                    plain_text(&mut payload)?;
                    self.prefixes.insert(team, plain_text(&mut payload)?);
                } else {
                    self.prefixes.remove(&team);
                }
            }
        }
        Ok(packets.len())
    }

    /// The title and the lines from top to bottom. The team of the plugin's line `§2` is
    /// `puffkin.line.2`.
    fn text(&self) -> Vec<String> {
        let Some(title) = self.titles.get(&self.shown) else {
            return Vec::new();
        };
        let lines = self.lines.iter().filter(|(name, ..)| *name == self.shown);
        let lines = lines.map(|(.., holder)| {
            let index = holder.strip_prefix('§');
            index.map_or_else(
                || holder.clone(),
                |index| {
                    let index = u8::from_str_radix(index, 16).unwrap_or(u8::MAX);
                    self.prefixes[&format!("puffkin.line.{index}")].clone()
                },
            )
        });
        std::iter::once(title.clone()).chain(lines).collect()
    }
}

/// Reads a text component that is only a string.
fn plain_text(payload: &mut &[u8]) -> Result<String, Box<dyn std::error::Error>> {
    const STRING_TAG: u8 = 8;
    if payload.get_u8()? != STRING_TAG {
        return Err("a text with more than a string".into());
    }
    let length = usize::from(payload.get_u16_be()?);
    let (text, rest) = payload.split_at_checked(length).ok_or("a cut off text")?;
    *payload = rest;
    Ok(String::from_utf8(text.to_vec())?)
}

#[tokio::test]
async fn a_sidebar_of_a_plugin_only_sends_what_changes() -> TestResult {
    let text = |text: &str| TextComponent::text(text.to_owned());
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let world = server.worlds.load()[0].clone();
    let mut first = Client::join(&server, &world, 1)?;
    let mut second = Client::admit(&server, &world, 2)?;
    let (mut left, mut right) = (ClientSidebar::default(), ClientSidebar::default());

    let sidebar = Sidebar::new(text("Sky"));
    sidebar.set_lines(vec![text("Coins: 1"), text(""), text("")]);
    first.player.show_sidebar(&sidebar);
    left.update(&mut first).await?;
    assert_eq!(left.text(), ["Sky", "Coins: 1", "", ""]);
    // A client that is still joining gets it after the scoreboard
    second.player.show_sidebar(&sidebar);
    assert_eq!(right.update(&mut second).await?, 0);
    server.initialize_scoreboard(&second.player);
    right.update(&mut second).await?;
    assert_eq!(right.text(), left.text());

    sidebar.set_line(2, text("example.com"));
    assert_eq!(left.update(&mut first).await?, 1);
    assert_eq!(right.update(&mut second).await?, 1);
    sidebar.set_line(2, text("example.com"));
    sidebar.set_line_for(&first.player, 0, Some(text("Coins: 5")));
    assert_eq!(left.update(&mut first).await?, 1);
    assert_eq!(right.update(&mut second).await?, 0);
    assert_eq!(left.text(), ["Sky", "Coins: 5", "", "example.com"]);
    assert_eq!(right.text(), ["Sky", "Coins: 1", "", "example.com"]);

    sidebar.set_title(text("Land"));
    sidebar.set_lines(vec![text("a"), text("b")]);
    left.update(&mut first).await?;
    assert_eq!(left.text(), ["Land", "Coins: 5", "b"]);
    sidebar.set_lines_for(&first.player, Vec::new());
    left.update(&mut first).await?;
    assert_eq!(left.text(), ["Land", "a", "b"]);

    // The scoreboard waits until no plugin shows anything
    for input in [
        "scoreboard objectives add kills dummy",
        "scoreboard objectives setdisplay sidebar kills",
        "scoreboard players set Steve kills 3",
    ] {
        run(&server, &world, input).map_err(|error| error.message.get_text())?;
    }
    let other = Sidebar::new(text("Other"));
    first.player.show_sidebar(&other);
    left.update(&mut first).await?;
    assert_eq!(left.text(), ["Other"]);
    other.hide_from_all();
    left.update(&mut first).await?;
    assert_eq!(left.text(), ["Land", "a", "b"]);
    drop(first.player.lock_or_create_java_scoreboard());
    first.player.reset_scoreboard();
    left.update(&mut first).await?;
    assert_eq!(left.text(), ["Land", "a", "b"]);
    sidebar.hide_from_all();
    left.update(&mut first).await?;
    assert_eq!(left.text(), ["kills", "Steve"]);
    assert!(left.prefixes.is_empty());
    shutdown(&server).await;
    Ok(())
}
