use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Sends Java players to other Puffkin servers of a network without a new connection.
///
/// `transfer` uses it by itself where it can, and the transfer packet everywhere else.
#[derive(Deserialize, Serialize, Clone, Default, toml_spanner::Toml)]
#[serde(default)]
#[toml(ignore_unknown_fields, recoverable)]
pub struct SeamlessTransferConfig {
    /// Whether players can leave to and arrive from other servers this way.
    #[toml(default = Self::default().enabled)]
    pub enabled: bool,
    /// A long random text that is the same on all servers of the network. Whoever knows it can
    /// send players here without a login.
    #[toml(default = Self::default().secret)]
    pub secret: String,
    /// Where this server reaches all others, as `host:port`. What listens there leads the
    /// connection to the right one. Empty means that they are at the address players go to.
    #[toml(default = Self::default().through)]
    pub through: String,
    /// A folder that this server and others on the same machine can reach, to pass connections on
    /// between containers on Linux. Empty if they do not run in containers.
    #[toml(default = Self::default().socket_folder)]
    pub socket_folder: PathBuf,
}

impl SeamlessTransferConfig {
    /// Enough to make guessing hopeless.
    pub const MIN_SECRET_LENGTH: usize = 32;
}
