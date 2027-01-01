use serde::{Deserialize, Serialize};

/// Settings for water and lava.
#[derive(Deserialize, Serialize, Clone, Copy, Default, toml_spanner::Toml)]
#[serde(default)]
#[toml(ignore_unknown_fields, recoverable)]
pub struct FluidsConfig {
    /// Ticks between two blocks of a generator for cobblestone, stone or basalt. Lava decides
    /// with 0, as in vanilla.
    #[toml(default = Self::default().generator_ticks)]
    pub generator_ticks: u32,
}
