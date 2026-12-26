//! Who uses Axiom, from the greeting to the last packet.

use std::sync::{Arc, atomic::Ordering};

use puffkin_config::{AxiomConfig, axiom::AxiomMismatchAction};
use puffkin_core::{net::ClientPlatform, server::Server, world::World};
use puffkin_data::packet::CURRENT_MC_VERSION;
use puffkin_java_multiversion::ClientBlockStates;
use puffkin_protocol::{
    VarInt,
    ser::{NetworkReadExt, NetworkWriteExt, ReadingError},
};
use puffkin_util::{
    permission::{Permission as Node, PermissionDefault},
    version::JavaMinecraftVersion,
};
use tracing::warn;

use crate::{
    Axiom, annotations, blueprints,
    budget::{BudgetUpdate, SectionBudget},
    context::Context,
    entities::ENTITY_DATA,
    heightmaps, hotbars, lock, markers,
    permission::{Permission, Restrictions, is_operator},
    properties,
    protocol::{ClientVersion, Protocol},
    tunnel::PartialPacket,
    wire::ClientBlocks,
};

const NO_PERMISSION: &str = "You don't have permission to use Axiom. Give yourself /op or \
                             axiom.default (if using a permission plugin)";

/// How far the greeting of a player got.
#[derive(Default)]
pub enum Phase {
    /// Not greeted yet.
    #[default]
    New,
    /// Knows that the permission is missing.
    Refused,
    /// The version of the mod or the game doesn't work here.
    Unsupported,
    /// Got this handshake id. Players without the mod stay here.
    Greeted(i64),
    /// Uses Axiom.
    Active(ClientBlocks),
}

#[derive(Default)]
pub struct Session {
    phase: Phase,
    /// Whether the join event was there. The client can say hello before that.
    joined: bool,
    /// What the client uses if it is older than protocol 10.
    older: Option<ClientVersion>,
    /// Whether the client told its channels and doesn't listen to entity data.
    lacks_entity_data: bool,
    /// The packet that is arriving in parts.
    pub partial: PartialPacket,
    budget: Option<SectionBudget>,
    section_limit: u32,
    /// The setting of every permission. Empty for operators, who don't need it.
    explicit: Vec<Option<bool>>,
    /// The permission that was asked about last.
    last_asked: usize,
    /// What the client knows.
    restrictions: Option<Restrictions>,
}

impl Session {
    pub const fn blocks(&self) -> Option<&ClientBlocks> {
        match &self.phase {
            Phase::Active(blocks) => Some(blocks),
            _ => None,
        }
    }

    pub fn join(&mut self) {
        if self.joined {
            // Of a connection that this one replaces.
            *self = Self::default();
        }
        self.joined = true;
    }

    /// Forgets everything except for what is known about the client.
    fn restart(&mut self, phase: Phase) {
        *self = Self {
            phase,
            joined: self.joined,
            older: self.older,
            lacks_entity_data: self.lacks_entity_data,
            ..Self::default()
        };
    }

    /// Refills the budget or creates it.
    fn refill(&mut self) -> Option<BudgetUpdate> {
        if let Some(budget) = &mut self.budget {
            return budget.refill(self.section_limit);
        }
        let (budget, update) = SectionBudget::new(self.section_limit);
        self.budget = Some(budget);
        Some(update)
    }
}

fn limit_node(name: &str) -> String {
    format!("axiomlimits.{name}")
}

/// Operators only get the other limits if someone gives them the permission.
pub fn register_limits(server: &Server, config: &AxiomConfig) {
    for name in config.limits.keys() {
        let node = Node::new(
            &limit_node(name),
            "Uses this limit of the Axiom config",
            PermissionDefault::Deny,
        );
        if let Err(error) = server.permission_manager.register_permission(node) {
            warn!("Failed to register an Axiom limit: {error}");
        }
    }
}

impl Context<'_> {
    /// Greets players who joined and keeps limits and permissions of the others up to date.
    /// Permissions are only checked with `check`.
    pub fn tick(self, check: bool) {
        let ClientPlatform::Java(_) = self.player.client.as_ref() else {
            return;
        };
        self.refill_budget();
        self.refresh_permissions();
        // Clients without the mod never answer the greeting.
        let waits = |session: &mut Session| {
            !session.joined || matches!(session.phase, Phase::Greeted(_) | Phase::Unsupported)
        };
        if !check || self.axiom.with_session(self.player, waits) != Some(false) {
            return;
        }

        let allowed = self.may(Permission::Use);
        let mut sessions = lock(&self.axiom.sessions);
        let Some(Session { phase, older, .. }) = sessions.get_mut(&self.player.gameprofile.id)
        else {
            return;
        };
        match phase {
            Phase::Active(_) if allowed => {
                drop(sessions);
                self.update_limits();
            }
            Phase::Active(_) => {
                drop(sessions);
                self.deactivate();
            }
            Phase::New | Phase::Refused if allowed => {
                if let Some(client) = *older {
                    drop(sessions);
                    self.activate(client);
                    return;
                }
                // 0 is not a valid id.
                let id = rand::random_range(1..=i64::MAX);
                *phase = Phase::Greeted(id);
                drop(sessions);
                self.send("axiom:hello", |data| data.write_i64_be(id));
            }
            Phase::New => {
                *phase = Phase::Refused;
                drop(sessions);
                self.goodbye(NO_PERMISSION);
            }
            _ => {}
        }
    }

    fn deactivate(self) {
        self.axiom
            .with_session(self.player, |session| session.restart(Phase::New));
        self.player
            .ignores_block_triggers
            .store(false, Ordering::Relaxed);
        self.send("axiom:enable", |data| data.write_bool(false));
    }

    fn refill_budget(self) {
        let update = self
            .axiom
            .with_session(self.player, |session| {
                let protocol = session.blocks()?.protocol();
                // Older clients only know the limit.
                session.refill().filter(|_| protocol >= Protocol::V9)
            })
            .flatten();
        if let Some(BudgetUpdate { added, limit }) = update {
            self.send("axiom:update_available_dispatch_sends", |data| {
                data.write_var_int(&VarInt(added))?;
                data.write_var_int(&VarInt(limit as i32))
            });
        }
    }

    /// Takes sections from the budget of the player. Kicks clients that ignore it. Older ones
    /// don't say what they think is left, and may not even know that there is a limit.
    pub fn use_sections(self, sections: usize, client_available: Option<i32>) -> bool {
        let within_limit = self
            .axiom
            .with_session(self.player, |session| {
                let limit = session.section_limit;
                session
                    .budget
                    .as_mut()
                    .is_some_and(|budget| budget.take(sections, client_available, limit))
            })
            .unwrap_or_default();
        if !within_limit {
            let message = "You are sending updates too fast!".to_string();
            if client_available.is_some() {
                self.kick(message);
            } else {
                self.warn(message);
            }
        }
        within_limit
    }

    fn section_limit(self) -> u32 {
        let config = &self.axiom.config;
        config
            .limits
            .iter()
            .filter(|(name, _)| self.player.has_permission(self.server, &limit_node(name)))
            .map(|(_, limit)| limit.section_rate_limit)
            .max()
            .unwrap_or(config.section_rate_limit)
    }

    /// Asks about one permission per tick, and about all of them the first time. There are over
    /// a hundred, and plugins that run on Java take their time to answer.
    fn refresh_permissions(self) {
        const COUNT: usize = Permission::EVERY.len();
        if is_operator(self.player) {
            return;
        }
        let asked = self.axiom.with_session(self.player, |session| {
            session.blocks()?;
            if session.explicit.is_empty() {
                return Some(0..COUNT);
            }
            session.last_asked = (session.last_asked + 1) % COUNT;
            Some(session.last_asked..session.last_asked + 1)
        });
        let Some(asked) = asked.flatten() else {
            return;
        };
        let answers: Vec<_> = Permission::EVERY[asked.clone()]
            .iter()
            .map(|permission| permission.explicit(self.server, self.player))
            .collect();
        self.axiom.with_session(self.player, |session| {
            session.explicit.resize(COUNT, None);
            session.explicit[asked].copy_from_slice(&answers);
        });
    }

    fn update_limits(self) {
        let limit = self.section_limit();
        let reach = self.axiom.config.infinite_reach_limit;
        let changed = self.axiom.with_session(self.player, |session| {
            session.section_limit = limit;
            let restrictions = if is_operator(self.player) {
                Restrictions::none(reach, limit)
            } else {
                Restrictions::new(&session.explicit, reach, limit)
            };
            let changed = session.restrictions.as_ref() != Some(&restrictions);
            session.restrictions = Some(restrictions.clone());
            let protocol = session.blocks()?.protocol();
            changed.then_some((restrictions, protocol))
        });
        if let Some((restrictions, protocol)) = changed.flatten() {
            let annotations = self.axiom.config.annotations;
            self.send("axiom:restrictions", |data| {
                restrictions.write(data, protocol, annotations)
            });
        }
    }

    /// Only clients with the mod say hello, since protocol 10 as an answer to the greeting.
    pub fn hello(self, reader: &mut &[u8]) -> Result<(), ReadingError> {
        let config = &self.axiom.config;
        let api_version = reader.get_var_int()?.0;
        let protocol = if let Some(protocol) = Protocol::from_api_version(api_version) {
            protocol
        } else {
            let (problem, closest) = if api_version < Protocol::OLDEST as i32 {
                let problem = "you're on an outdated version! Please update to the latest version \
                               of Axiom to use it on this server.";
                (problem, Protocol::OLDEST)
            } else {
                ("server hasn't updated Axiom yet.", Protocol::CURRENT)
            };
            let message = format!(
                "Unable to use Axiom, {problem} (C={api_version} S={})",
                Protocol::CURRENT as i32
            );
            if !self.mismatch(message, config.unsupported_axiom_version) {
                return Ok(());
            }
            closest
        };
        let mut data_version = if protocol >= Protocol::V7 {
            Some(reader.get_var_int()?.0)
        } else {
            None
        };
        let mut version = if protocol >= Protocol::V8 {
            JavaMinecraftVersion::from_protocol(reader.get_var_int()?.0 as u32)
        } else {
            let client = self.player.client.java();
            client.map_or(CURRENT_MC_VERSION, |client| client.version.load())
        };
        if version != CURRENT_MC_VERSION && !puffkin_java_multiversion::supports(version) {
            let message = format!(
                "Axiom: Incompatible Minecraft version detected (client {version}, server \
                 {CURRENT_MC_VERSION})"
            );
            if !self.mismatch(message, config.unsupported_minecraft_version) {
                return Ok(());
            }
            version = CURRENT_MC_VERSION;
            data_version = None;
        }
        let lacks_entity_data = self
            .axiom
            .with_session(self.player, |session| session.lacks_entity_data);
        let client = ClientVersion::new(
            protocol,
            version,
            data_version,
            lacks_entity_data != Some(true),
        );
        if protocol < Protocol::V10 {
            // The next check turns it on if the player has the permission.
            self.start_session(Phase::New, Some(client));
            return Ok(());
        }

        let id = reader.get_i64_be()?;
        let expected = self.axiom.with_session(
            self.player,
            |session| matches!(session.phase, Phase::Greeted(expected) if expected == id),
        );
        if expected != Some(true) {
            self.goodbye("Invalid handshake ID");
            return Ok(());
        }
        if !self.may(Permission::Use) {
            self.axiom
                .with_session(self.player, |session| session.phase = Phase::Refused);
            self.goodbye("Missing axiom.use permission");
            return Ok(());
        }
        self.activate(client);
        Ok(())
    }

    /// Mod loaders tell the channels of their mods before those start to send.
    pub fn register_channels(self, channels: &[u8]) {
        let channels = || channels.split(|byte| *byte == 0);
        if !channels().any(|channel| channel.starts_with(b"axiom:")) {
            return;
        }
        let knows_entity_data = channels().any(|channel| channel == ENTITY_DATA.as_bytes());
        lock(&self.axiom.sessions)
            .entry(self.player.gameprofile.id)
            .or_default()
            .lacks_entity_data = !knows_entity_data;
    }

    /// Returns whether the player can use Axiom anyway.
    fn mismatch(self, message: String, action: AxiomMismatchAction) -> bool {
        self.goodbye(&message);
        match action {
            AxiomMismatchAction::Warn => self.warn(message),
            AxiomMismatchAction::Kick => self.kick(message),
            AxiomMismatchAction::Ignore => return true,
        }
        self.start_session(Phase::Unsupported, None);
        false
    }

    /// Older clients say hello on their own, which can be before the join event.
    fn start_session(self, phase: Phase, older: Option<ClientVersion>) {
        if self.player.client.closed() {
            return;
        }
        let mut sessions = lock(&self.axiom.sessions);
        let session = sessions.entry(self.player.gameprofile.id).or_default();
        session.older = older;
        session.restart(phase);
    }

    fn activate(self, client: ClientVersion) {
        let config = &self.axiom.config;
        let blocks = ClientBlocks::new(
            client,
            ClientBlockStates::new(client.minecraft).map(Arc::new),
            self.axiom.rules.disallowed_blocks.clone(),
        );
        self.send("axiom:enable", |data| {
            client.write_enable(data, config.max_packet_size, &self.axiom.channels)
        });
        let section_limit = self.section_limit();
        self.axiom.with_session(self.player, |session| {
            session.restart(Phase::Active(blocks));
            session.section_limit = section_limit;
        });
        self.refill_budget();
        self.refresh_permissions();
        self.update_limits();
        hotbars::send_all(self);
        self.enter_world(&self.player.world());
        blueprints::send_list_to(self);
        heightmaps::send_all(self);
    }

    /// Sends what the client has to know about a world.
    pub fn enter_world(self, world: &World) {
        properties::send_all(self, world);
        markers::send_all(self, world);
        annotations::send_all(self, world);
    }
}

impl Axiom {
    pub fn has_users(&self, world: &World) -> bool {
        let sessions = lock(&self.sessions);
        world.players.load().iter().any(|player| {
            sessions
                .get(&player.gameprofile.id)
                .is_some_and(|session| session.blocks().is_some())
        })
    }

    /// Everyone in a world who uses Axiom.
    pub fn for_each_user(&self, server: &Arc<Server>, world: &World, visit: impl Fn(Context)) {
        for player in world.players.load().iter() {
            let context = self.context(server, player);
            if context.is_active() {
                visit(context);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use puffkin_core::{
        content::Content,
        plugin::{
            player::player_join::PlayerJoinEvent, server::server_tick_start::ServerTickStartEvent,
        },
    };
    use puffkin_data::{
        dimension::Dimension,
        packet::{CURRENT_MC_VERSION, clientbound::play::CUSTOM_PAYLOAD},
    };
    use puffkin_protocol::{
        java::{client::play::CKeepAlive, packet_decoder::TCPNetworkDecoder},
        ser::NetworkReadExt,
    };
    use puffkin_test_support::{java_sound_recipient, read_java_packets_through_marker, server};
    use puffkin_util::{permission::PermissionLvl, text::TextComponent};

    use crate::CHECK_INTERVAL;

    /// A tick can see players before their join event, which starts the session.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn players_are_greeted_once_they_joined() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = server(&folder, Content::EMPTY).await?;
        crate::register(&server);
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, peer) = java_sound_recipient(&server, &world, "Builder")?;
        player.permission_lvl.store(PermissionLvl::Four);

        let events = &server.plugin_manager;
        for joined in [false, true] {
            if joined {
                let event = PlayerJoinEvent::new(player.clone(), TextComponent::empty());
                events.fire(&server, event).await;
            }
            for tick in 0..CHECK_INTERVAL as i32 {
                events.fire(&server, ServerTickStartEvent::new(tick)).await;
            }
        }

        player.try_send_client_packet(&CKeepAlive::new(1));
        let mut decoder = TCPNetworkDecoder::new(tokio::io::BufReader::new(peer));
        let packets = read_java_packets_through_marker(&mut decoder, CURRENT_MC_VERSION, 1).await?;
        let channels = packets
            .iter()
            .filter(|packet| packet.id == CUSTOM_PAYLOAD.0)
            .map(|packet| packet.payload.as_ref().get_str())
            .collect::<Result<Vec<_>, _>>()?;
        assert_eq!(
            channels,
            ["minecraft:register", "axiom:hello"].map(Box::from)
        );
        server.shutdown().await;
        Ok(())
    }
}
