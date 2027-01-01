use std::net::SocketAddr;

use serde::{Deserialize, Serialize};

use super::optional_string;

/// Opus encoder preset that clients use.
#[derive(
    Deserialize, Serialize, Clone, Copy, Debug, Default, PartialEq, Eq, toml_spanner::Toml,
)]
#[serde(rename_all = "UPPERCASE")]
#[toml(rename_all = "UPPERCASE")]
pub enum VoiceCodec {
    /// Tuned for speech.
    #[default]
    Voip = 0,
    /// Tuned for music and other sounds.
    Audio = 1,
    /// Lowest delay.
    #[serde(rename = "RESTRICTED_LOWDELAY")]
    #[toml(rename = "RESTRICTED_LOWDELAY")]
    RestrictedLowdelay = 2,
}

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
    /// Host, `host:port` or port that clients connect to, for example a protection service in
    /// front of the server.
    /// Empty uses the address they joined with.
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
    /// Opus encoder preset: `VOIP`, `AUDIO` or `RESTRICTED_LOWDELAY`.
    #[toml(default = Self::default().codec)]
    pub codec: VoiceCodec,
    /// Largest audio packet clients send, in bytes. Lower it if a tunnel drops large packets.
    #[toml(default = Self::default().mtu_size)]
    pub mtu_size: u16,
    /// Voice chat messages a player may send per second over the game connection, such as joining
    /// a group. -1 turns the limit off.
    #[toml(default = Self::default().tcp_rate_limit)]
    pub tcp_rate_limit: i32,
    /// Milliseconds between keep-alive packets. A connection times out after ten of them.
    #[toml(default = Self::default().keep_alive)]
    pub keep_alive: u32,
    /// Whether nearby players hear spectators.
    #[toml(default = Self::default().spectator_interaction)]
    pub spectator_interaction: bool,
    /// Whether a spectator talks to the player they are spectating.
    #[toml(default = Self::default().spectator_player_possession)]
    pub spectator_player_possession: bool,
    /// Whether Java players without a compatible mod are kicked.
    #[toml(default = Self::default().force_voice_chat)]
    pub force_voice_chat: bool,
    /// Milliseconds a joining player's mod has to report before `force_voice_chat` kicks them.
    #[toml(default = Self::default().login_timeout)]
    pub login_timeout: u32,
    /// Whether to answer voice pings from outside the game, such as monitoring.
    #[toml(default = Self::default().allow_pings)]
    pub allow_pings: bool,
    /// Lets the voice channels of plugins reach over several servers.
    #[toml(default = Self::default().shared)]
    pub shared: SharedVoiceConfig,
}

/// Connects the servers of a network, so that the shared voice channels of plugins reach over all
/// of them.
#[derive(Deserialize, Serialize, Clone, toml_spanner::Toml)]
#[serde(default)]
#[toml(ignore_unknown_fields, recoverable)]
pub struct SharedVoiceConfig {
    /// Whether this server takes part.
    #[toml(default = Self::default().enabled)]
    pub enabled: bool,
    /// A long random text that is the same on all servers of the network. Whoever knows it can
    /// listen to shared channels and speak in them.
    #[toml(default = Self::default().secret)]
    pub secret: String,
    /// UDP address where this server takes the others.
    #[toml(default = Self::default().address, with = toml_spanner::helper::parse_string)]
    pub address: SocketAddr,
    /// Where the others are, as `host:port`. It is enough if one of two servers names the other.
    #[toml(default = Self::default().servers)]
    pub servers: Vec<String>,
}

impl SharedVoiceConfig {
    /// Enough to make guessing hopeless.
    const MIN_SECRET_LENGTH: usize = 32;

    pub(crate) fn validate(&self) {
        if !self.enabled {
            return;
        }
        assert!(
            self.secret.len() >= Self::MIN_SECRET_LENGTH,
            "The secret for shared voice channels must have at least {} characters",
            Self::MIN_SECRET_LENGTH
        );
        for server in &self.servers {
            let is_valid = server.rsplit_once(':').is_some_and(|(host, port)| {
                !host.is_empty() && port.parse::<u16>().is_ok_and(|port| port > 0)
            });
            assert!(
                is_valid,
                "The servers for shared voice channels must be host:port, and not \"{server}\""
            );
        }
    }
}

impl Default for SharedVoiceConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            secret: String::new(),
            address: SocketAddr::from(([0, 0, 0, 0], 24455)),
            servers: Vec::new(),
        }
    }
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
            codec: VoiceCodec::Voip,
            mtu_size: 1275,
            tcp_rate_limit: 16,
            keep_alive: 1000,
            spectator_interaction: false,
            spectator_player_possession: false,
            force_voice_chat: false,
            login_timeout: 10_000,
            allow_pings: true,
            shared: SharedVoiceConfig::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::VoiceChatConfig;
    use crate::{LoadConfiguration, PuffkinConfig};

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

    fn is_accepted(change: impl FnOnce(&mut VoiceChatConfig)) -> bool {
        let mut config = PuffkinConfig::default();
        change(&mut config.advanced.networking.voice_chat);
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

    #[test]
    fn unusable_limits_are_rejected() {
        for (accepted, mtu_size, tcp_rate_limit, keep_alive) in [
            (true, 512, -1, 1000),
            (true, 1275, 1, 60_000),
            (false, 511, 16, 1000),
            (false, 1276, 16, 1000),
            (false, 1275, 0, 1000),
            (false, 1275, -2, 1000),
            (false, 1275, 16, 999),
            (false, 1275, 16, 60_001),
        ] {
            assert_eq!(
                is_accepted(|config| {
                    config.mtu_size = mtu_size;
                    config.tcp_rate_limit = tcp_rate_limit;
                    config.keep_alive = keep_alive;
                }),
                accepted,
                "{mtu_size} bytes, {tcp_rate_limit} per second, {keep_alive} ms"
            );
        }
        assert!(is_accepted(|config| config.login_timeout = 100));
        assert!(!is_accepted(|config| config.login_timeout = 99));
    }

    #[test]
    fn shared_channels_need_a_secret_and_ports() {
        for (accepted, secret, server) in [
            (true, "0123456789abcdef0123456789abcdef", "10.0.0.2:24455"),
            (true, "0123456789abcdef0123456789abcdef", "lobby:24455"),
            (false, "0123456789abcdef0123456789abcde", "lobby:24455"),
            (false, "0123456789abcdef0123456789abcdef", "lobby"),
            (false, "0123456789abcdef0123456789abcdef", "lobby:0"),
            (false, "0123456789abcdef0123456789abcdef", ":24455"),
        ] {
            let change = |config: &mut VoiceChatConfig| {
                config.shared.enabled = true;
                config.shared.secret = secret.to_owned();
                config.shared.servers = vec![server.to_owned()];
            };
            assert_eq!(is_accepted(change), accepted, "{secret} {server}");
        }
        assert!(is_accepted(|config| config.shared.secret = "short".into()));
    }
}
