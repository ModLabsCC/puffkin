use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// What happens to a player whose Axiom does not fit this server.
#[derive(
    Deserialize, Serialize, Clone, Copy, Debug, Default, PartialEq, Eq, toml_spanner::Toml,
)]
#[serde(rename_all = "snake_case")]
#[toml(rename_all = "snake_case")]
pub enum AxiomMismatchAction {
    /// Turn Axiom off for the player and tell them why.
    #[default]
    Warn,
    /// Disconnect the player.
    Kick,
    /// Let the player use Axiom anyway.
    Ignore,
}

/// Limits for players with the permission `axiomlimits.<name>`.
#[derive(Deserialize, Serialize, Clone, Debug, PartialEq, Eq, toml_spanner::Toml)]
#[serde(default)]
#[toml(ignore_unknown_fields, recoverable)]
pub struct AxiomLimit {
    /// Chunk sections these players may change per second.
    #[toml(default = Self::default().section_rate_limit)]
    pub section_rate_limit: u32,
}

impl Default for AxiomLimit {
    fn default() -> Self {
        Self {
            section_rate_limit: AxiomConfig::DEFAULT_SECTION_RATE_LIMIT,
        }
    }
}

/// Configuration for players using the Axiom world editing mod.
///
/// Operators can use everything. Other players need permissions such as `axiom.default`.
#[derive(Deserialize, Serialize, Clone, Debug, toml_spanner::Toml)]
#[serde(default)]
#[toml(ignore_unknown_fields, recoverable)]
pub struct AxiomConfig {
    /// Whether players with the mod and the permission can use Axiom.
    #[toml(default = Self::default().enabled)]
    pub enabled: bool,
    /// What happens if the player's Axiom is too old or too new: `warn`, `kick` or `ignore`.
    #[toml(default = Self::default().unsupported_axiom_version)]
    pub unsupported_axiom_version: AxiomMismatchAction,
    /// What happens if the blocks of the player's Minecraft version can't be translated: `warn`,
    /// `kick` or `ignore`.
    #[toml(default = Self::default().unsupported_minecraft_version)]
    pub unsupported_minecraft_version: AxiomMismatchAction,
    /// How far away players can load chunks to view and edit them, in chunks. 0 only allows
    /// loaded chunks.
    #[toml(default = Self::default().max_chunk_load_distance)]
    pub max_chunk_load_distance: u32,
    /// Changed chunks sent per world and tick. 0 is unlimited.
    #[toml(default = Self::default().max_chunk_sends_per_tick)]
    pub max_chunk_sends_per_tick: u32,
    /// Chunk sections a player may change per second.
    #[toml(default = Self::default().section_rate_limit)]
    pub section_rate_limit: u32,
    /// Other limits for players with the permission `axiomlimits.<name>`.
    #[toml(default = Self::default().limits)]
    pub limits: HashMap<String, AxiomLimit>,
    /// Largest packet a client may send, in bytes. Axiom before version 6 sends at most 1 MiB.
    #[toml(default = Self::default().max_packet_size)]
    pub max_packet_size: u32,
    /// Whether to accept much longer lists and larger block entities. Not for public servers.
    #[toml(default = Self::default().allow_large_payloads)]
    pub allow_large_payloads: bool,
    /// How far players with infinite reach can build, in blocks. -1 is unlimited.
    #[toml(default = Self::default().infinite_reach_limit)]
    pub infinite_reach_limit: i32,
    /// Whether views can teleport players to another world.
    #[toml(default = Self::default().allow_teleport_between_worlds)]
    pub allow_teleport_between_worlds: bool,
    /// Worlds that can be edited, for example `minecraft:overworld`. Empty allows every world.
    #[toml(default = Self::default().allowed_worlds)]
    pub allowed_worlds: Vec<String>,
    /// Worlds that can't be edited.
    #[toml(default = Self::default().blocked_worlds)]
    pub blocked_worlds: Vec<String>,
    /// Blocks that can't be placed, for example `minecraft:oak_stairs[waterlogged=true]`.
    #[toml(default = Self::default().disallowed_blocks)]
    pub disallowed_blocks: Vec<String>,
    /// Entities that can be spawned, changed and deleted. Empty allows every entity.
    #[toml(default = Self::default().allowed_entities)]
    pub allowed_entities: Vec<String>,
    /// Entities that can't be spawned, changed or deleted.
    #[toml(default = Self::default().blocked_entities)]
    pub blocked_entities: Vec<String>,
    /// Whether clients can only set harmless entity data. Turning it off is not for public
    /// servers.
    #[toml(default = Self::default().sanitize_entities)]
    pub sanitize_entities: bool,
    /// Whether players can see and change marker entities.
    #[toml(default = Self::default().show_markers)]
    pub show_markers: bool,
    /// Whether players can share blueprints through the server.
    #[toml(default = Self::default().blueprint_sharing)]
    pub blueprint_sharing: bool,
    /// Whether players can leave annotations in the world.
    #[toml(default = Self::default().annotations)]
    pub annotations: bool,
    /// Whether to log changes of many blocks.
    #[toml(default = Self::default().log_large_changes)]
    pub log_large_changes: bool,
}

impl AxiomConfig {
    /// The plugin's limit for changed chunk sections per second.
    const DEFAULT_SECTION_RATE_LIMIT: u32 = 1024;
}

impl Default for AxiomConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            unsupported_axiom_version: AxiomMismatchAction::Warn,
            unsupported_minecraft_version: AxiomMismatchAction::Warn,
            max_chunk_load_distance: 256,
            max_chunk_sends_per_tick: 0,
            section_rate_limit: Self::DEFAULT_SECTION_RATE_LIMIT,
            limits: HashMap::new(),
            max_packet_size: 0x0020_0000,
            allow_large_payloads: false,
            infinite_reach_limit: 256,
            allow_teleport_between_worlds: true,
            allowed_worlds: Vec::new(),
            blocked_worlds: Vec::new(),
            disallowed_blocks: Vec::new(),
            allowed_entities: Vec::new(),
            blocked_entities: Vec::new(),
            sanitize_entities: true,
            show_markers: false,
            blueprint_sharing: false,
            annotations: false,
            log_large_changes: false,
        }
    }
}
