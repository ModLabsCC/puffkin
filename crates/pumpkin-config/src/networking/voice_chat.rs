use std::net::SocketAddr;

use serde::{Deserialize, Serialize};

use super::optional_string;

/// Configuration for players using the Simple Voice Chat mod.
#[derive(Deserialize, Serialize, Clone, toml_spanner::Toml)]
#[serde(default)]
#[toml(ignore_unknown_fields, recoverable)]
pub struct VoiceChatConfig {
    /// Whether players with the mod can use voice chat.
    #[toml(default = Self::default().enabled)]
    pub enabled: bool,
    /// UDP address for voice. Empty uses the address and port of the Java listener.
    #[serde(with = "optional_string")]
    #[toml(default = Self::default().address, with = optional_string)]
    pub address: Option<SocketAddr>,
    /// Host, `host:port` or port that clients connect to. Empty uses the address they joined with.
    #[toml(default = Self::default().public_address)]
    pub public_address: String,
    /// How far a normal voice carries, in blocks.
    #[toml(default = Self::default().max_distance)]
    pub max_distance: f64,
    /// How far a whisper carries, in blocks.
    #[toml(default = Self::default().whisper_distance)]
    pub whisper_distance: f64,
    /// Whether players can create and join groups.
    #[toml(default = Self::default().groups)]
    pub groups: bool,
    /// Whether the mod lets players record what they hear.
    #[toml(default = Self::default().allow_recording)]
    pub allow_recording: bool,
}

impl Default for VoiceChatConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            address: None,
            public_address: String::new(),
            max_distance: 48.0,
            whisper_distance: 24.0,
            groups: true,
            allow_recording: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::VoiceChatConfig;
    use crate::{LoadConfiguration, PumpkinConfig};

    #[test]
    fn empty_voice_address_follows_java() {
        let config: VoiceChatConfig = toml::from_str("address = \"\"").unwrap();
        assert_eq!(config.address, None);
        assert!(
            toml::to_string(&config)
                .unwrap()
                .contains("\naddress = \"\"")
        );
    }

    #[test]
    fn explicit_voice_address_is_preserved() {
        let config: VoiceChatConfig = toml::from_str("address = \"127.0.0.1:24454\"").unwrap();
        assert_eq!(config.address.unwrap().to_string(), "127.0.0.1:24454");
    }

    fn is_accepted(set_distance: impl FnOnce(&mut VoiceChatConfig)) -> bool {
        let mut config = PumpkinConfig::default();
        set_distance(&mut config.advanced.networking.voice_chat);
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| config.validate())).is_ok()
    }

    #[test]
    fn unusable_distances_are_rejected() {
        assert!(is_accepted(|_| {}));
        for distance in [0.0, f64::NAN, f64::INFINITY, 1_000_001.0] {
            assert!(!is_accepted(|config| config.max_distance = distance));
            assert!(!is_accepted(|config| config.whisper_distance = distance));
        }
    }
}
