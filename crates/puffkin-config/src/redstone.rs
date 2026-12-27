use serde::{Deserialize, Serialize};

/// Settings for redstone.
#[derive(Deserialize, Serialize, Clone, Copy, Default, toml_spanner::Toml)]
#[serde(default)]
#[toml(ignore_unknown_fields, recoverable)]
pub struct RedstoneConfig {
    /// How redstone dust is worked out.
    #[toml(default = Self::default().mode)]
    pub mode: RedstoneMode,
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
