use serde::{Deserialize, Serialize};

/// Configuration for `/profiler` and automatic lag captures.
#[derive(Deserialize, Serialize, Clone, Debug, toml_spanner::Toml)]
#[serde(default)]
#[toml(ignore_unknown_fields, recoverable)]
pub struct ProfilerConfig {
    /// Whether to record a profile when ticks take longer than the tick rate allows.
    #[toml(default = Self::default().auto_capture)]
    pub auto_capture: bool,
    /// Length of an automatic capture in seconds.
    #[toml(default = Self::default().auto_capture_seconds)]
    pub auto_capture_seconds: u32,
    /// Shortest time between two automatic captures in seconds.
    #[toml(default = Self::default().auto_capture_cooldown)]
    pub auto_capture_cooldown: u32,
    /// How many automatic reports to keep. Reports started by a command are never deleted.
    #[toml(default = Self::default().max_auto_reports)]
    pub max_auto_reports: usize,
    /// Folder the reports are written to.
    #[toml(default = Self::default().directory)]
    pub directory: String,
}

impl Default for ProfilerConfig {
    fn default() -> Self {
        Self {
            auto_capture: true,
            auto_capture_seconds: 10,
            auto_capture_cooldown: 600,
            max_auto_reports: 20,
            directory: "profiles".to_owned(),
        }
    }
}
