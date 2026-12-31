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
}

impl SeamlessTransferConfig {
    /// Enough to make guessing hopeless.
    pub const MIN_SECRET_LENGTH: usize = 32;
}
