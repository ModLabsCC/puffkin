use serde::{Deserialize, Serialize};

/// Settings for redstone.
#[derive(Deserialize, Serialize, Clone, Copy, Default, toml_spanner::Toml)]
#[serde(default)]
#[toml(ignore_unknown_fields, recoverable)]
pub struct RedstoneConfig {
    /// How redstone dust is worked out.
    #[toml(default = Self::default().mode)]
    pub mode: RedstoneMode,
    /// Set by the start argument `--hide-redstone-tick-rate`, never by the file.
    #[serde(skip)]
    #[toml(skip)]
    pub hide_tick_rate: bool,
}

impl RedstoneConfig {
    /// Whether the game rule `puffkin:redstone_tick_rate` exists.
    #[must_use]
    pub fn has_tick_rate(&self) -> bool {
        self.mode == RedstoneMode::Optimized && !self.hide_tick_rate
    }
}

/// How redstone dust is worked out.
#[derive(Deserialize, Serialize, Clone, Copy, PartialEq, Eq, Default, toml_spanner::Toml)]
#[serde(rename_all = "lowercase")]
#[toml(rename_all = "lowercase")]
pub enum RedstoneMode {
    /// Block by block in vanilla's order.
    #[default]
    Vanilla,
    /// The whole network at once. Costs much less, but updates the blocks around it in another
    /// order.
    Optimized,
}
