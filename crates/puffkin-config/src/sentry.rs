use serde::{Deserialize, Serialize};

/// Configuration for the crash reports sent to Sentry.
#[derive(Deserialize, Serialize, Clone, Debug, toml_spanner::Toml)]
#[serde(default)]
#[toml(ignore_unknown_fields, recoverable)]
pub struct SentryConfig {
    /// Whether to report panics to the developers of Puffkin.
    #[toml(default = Self::default().enabled)]
    pub enabled: bool,
}

impl Default for SentryConfig {
    fn default() -> Self {
        Self { enabled: true }
    }
}
