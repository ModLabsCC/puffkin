use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// Configuration for the reports sent to Sentry.
#[derive(Deserialize, Serialize, Clone, Debug, toml_spanner::Toml)]
#[serde(default)]
#[toml(ignore_unknown_fields, recoverable)]
pub struct SentryConfig {
    /// Whether to report crashes and rejected packets to the developers of Puffkin. Only their own
    /// builds do that. Others need a `dsn`.
    #[toml(default = Self::default().enabled)]
    pub enabled: bool,
    /// Whether to also report lag. Needs `profiler.auto_capture`, which finds out what causes it.
    #[toml(default = Self::default().lag)]
    pub lag: bool,
    /// Optional DSN of another Sentry project that gets the reports.
    #[toml(default = Self::default().dsn)]
    pub dsn: Option<String>,
    /// Optional name of where the server runs, such as a hosting service.
    #[toml(default = Self::default().environment)]
    pub environment: Option<String>,
    /// Optional ID of whoever the server belongs to.
    #[toml(default = Self::default().user)]
    pub user: Option<String>,
    /// Tags that every report gets.
    #[toml(default = Self::default().tags)]
    pub tags: HashMap<String, String>,
}

impl Default for SentryConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            lag: false,
            dsn: None,
            environment: None,
            user: None,
            tags: HashMap::new(),
        }
    }
}
