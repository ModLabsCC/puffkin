use serde::{Deserialize, Serialize};

/// Configuration for new releases of Puffkin.
#[derive(Deserialize, Serialize, Clone, Debug, toml_spanner::Toml)]
#[serde(default)]
#[toml(ignore_unknown_fields, recoverable)]
pub struct UpdatesConfig {
    /// Whether to look for a new release on GitHub once a day, and to have `/update`. Turn it off
    /// where something else replaces the program.
    #[toml(default = Self::default().enabled)]
    pub enabled: bool,
    /// Whether to install a new release as soon as nobody is online.
    #[toml(default = Self::default().automatic)]
    pub automatic: bool,
}

impl Default for UpdatesConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            automatic: false,
        }
    }
}
