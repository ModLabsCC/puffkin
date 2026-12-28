use super::optional_string;
use crate::{CompressionConfig, PacketLimiterConfig};
use serde::{Deserialize, Serialize};
use std::net::{IpAddr, SocketAddr};
use std::num::NonZero;
use std::path::PathBuf;

/// Configuration for Bedrock authentication.
#[derive(Deserialize, Serialize, Clone, toml_spanner::Toml)]
#[serde(default)]
#[toml(ignore_unknown_fields, recoverable)]
pub struct BedrockAuthenticationConfig {
    /// Whether Xbox Live authentication is enabled/enforced.
    #[toml(default = Self::default().enabled)]
    pub enabled: bool,
    /// Optional custom authentication/discovery URL.
    #[toml(default = Self::default().url)]
    pub url: Option<String>,
    /// Connection timeout in milliseconds.
    #[toml(default = Self::default().connect_timeout)]
    pub connect_timeout: u32,
    /// Read timeout in milliseconds.
    #[toml(default = Self::default().read_timeout)]
    pub read_timeout: u32,
}

/// Configuration for Bedrock's HTTP/WebRTC `NetherNet` transport.
#[derive(Deserialize, Serialize, Clone, toml_spanner::Toml)]
#[serde(default)]
#[toml(ignore_unknown_fields, recoverable)]
pub struct NetherNetConfig {
    /// Whether clients may connect using `NetherNet`.
    #[toml(default = Self::default().enabled)]
    pub enabled: bool,
    /// TCP signaling and shared UDP status/ICE address.
    #[toml(default = Self::default().address, with = toml_spanner::helper::parse_string)]
    pub address: SocketAddr,
    /// Optional public IP advertised when the ICE address is behind NAT.
    #[serde(with = "optional_string")]
    #[toml(default = Self::default().external_ip, with = optional_string)]
    pub external_ip: Option<IpAddr>,
    /// PKCS#8 P-384 identity key retained across restarts for Trust On First Use.
    #[toml(default = Self::default().identity_key)]
    pub identity_key: PathBuf,
    /// Optional ICE server URLs. Use `external_ip` for NAT with the single-port UDP mux.
    #[toml(default = Self::default().stun_servers)]
    pub stun_servers: Vec<String>,
}

impl Default for NetherNetConfig {
    fn default() -> Self {
        let address = "0.0.0.0:19132"
            .parse()
            .unwrap_or_else(|_| std::net::SocketAddr::from(([0, 0, 0, 0], 19132)));
        Self {
            enabled: true,
            address,
            external_ip: None,
            identity_key: "nethernet-key.der".into(),
            stun_servers: Vec::new(),
        }
    }
}

impl Default for BedrockAuthenticationConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            url: None,
            connect_timeout: 5000,
            read_timeout: 5000,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::NetherNetConfig;

    #[test]
    fn empty_external_ip_uses_automatic_detection() {
        let config: NetherNetConfig = toml::from_str("external_ip = \"\"").unwrap();
        assert_eq!(config.external_ip, None);
        assert!(
            toml::to_string(&config)
                .unwrap()
                .contains("external_ip = \"\"")
        );
    }

    #[test]
    fn explicit_external_ip_is_preserved() {
        let config: NetherNetConfig = toml::from_str("external_ip = \"203.0.113.7\"").unwrap();
        assert_eq!(config.external_ip.unwrap().to_string(), "203.0.113.7");
    }
}

/// Configuration for showing the skins of Bedrock players to Java players.
#[derive(Deserialize, Serialize, Clone, toml_spanner::Toml)]
#[serde(default)]
#[toml(ignore_unknown_fields, recoverable)]
pub struct BedrockSkinsConfig {
    /// Whether Java players see the skins of Bedrock players. Java only accepts signed skins,
    /// so `api_url` receives the login data of every Bedrock player who joins in online mode.
    #[toml(default = Self::default().enabled)]
    pub enabled: bool,
    /// WebSocket URL of the API that converts and signs the skins. Use only one you trust.
    /// Has to start with `wss://`, except on this machine.
    #[toml(default = Self::default().api_url)]
    pub api_url: String,
    /// Whether Java players with the mod Customizable Player Models also see the 3D shape of
    /// the skins. Turn this off when a plugin of that mod runs on the server.
    #[toml(default = Self::default().cpm_models)]
    pub cpm_models: bool,
    /// Optional address of the 3D models of personas, which are skins from the character creator
    /// (template parameter `{xuid}`), for servers that can't reach Mojang.
    #[toml(default = Self::default().persona_url)]
    pub persona_url: Option<String>,
}

impl Default for BedrockSkinsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            api_url: "wss://api.modlabs.cc/ws".into(),
            cpm_models: true,
            persona_url: None,
        }
    }
}

/// Configuration for Bedrock Edition client connections.
#[derive(Deserialize, Serialize, Clone, toml_spanner::Toml)]
#[serde(default)]
#[toml(ignore_unknown_fields, recoverable)]
pub struct BedrockConfig {
    /// Whether Bedrock Edition Clients are Accepted.
    #[toml(default = Self::default().enabled)]
    pub enabled: bool,
    /// Whether online mode is enabled.
    #[toml(default = Self::default().online_mode)]
    pub online_mode: bool,
    /// The maximum number of players allowed on the server. Specifying `0` disables the limit.
    #[toml(default = Self::default().max_players)]
    pub max_players: u32,
    /// The maximum view distance for players.
    #[toml(default = Self::default().view_distance, with = crate::toml_adapters::serde_value)]
    pub view_distance: NonZero<u8>,
    /// The maximum simulated view distance.
    #[toml(default = Self::default().simulation_distance, with = crate::toml_adapters::serde_value)]
    pub simulation_distance: NonZero<u8>,
    /// Bedrock Edition packet compression settings.
    #[toml(default = Self::default().compression)]
    pub compression: CompressionConfig,
    /// Message of the Day; the server's description displayed on the status screen.
    /// Supports `MiniMessage` tags, for example `<gradient:red:gold>My <bold>server`.
    #[toml(default = Self::default().motd)]
    pub motd: String,
    /// Prefix prepended to Bedrock Edition player names, so they cannot collide with
    /// Java Edition account names on a cross-play server. Empty means no prefix.
    #[toml(default = Self::default().username_prefix)]
    pub username_prefix: String,
    /// Whether spaces in Bedrock Edition player names are replaced with underscores.
    /// Names containing spaces cannot be typed as command arguments.
    #[toml(default = Self::default().replace_username_spaces)]
    pub replace_username_spaces: bool,
    /// Bedrock Edition authentication settings.
    #[toml(default = Self::default().authentication)]
    pub authentication: BedrockAuthenticationConfig,
    /// Bedrock `NetherNet` transport settings.
    #[toml(default = Self::default().nethernet)]
    pub nethernet: NetherNetConfig,
    /// How Java players see the skins of Bedrock players.
    #[toml(default = Self::default().skins)]
    pub skins: BedrockSkinsConfig,
    /// Whether Bedrock client chunk blob caching is enabled.
    #[toml(default = Self::default().chunk_caching)]
    pub chunk_caching: bool,
    /// Packet rate limiting settings.
    #[toml(default = Self::default().packet_limiter)]
    pub packet_limiter: PacketLimiterConfig,
}

impl Default for BedrockConfig {
    fn default() -> Self {
        let view_distance = NonZero::new(16).unwrap_or(NonZero::<u8>::MIN);
        let simulation_distance = NonZero::new(16).unwrap_or(NonZero::<u8>::MIN);
        Self {
            enabled: true,
            online_mode: true,
            max_players: 1000,
            view_distance,
            simulation_distance,
            compression: CompressionConfig::default(),
            motd: "A Puffkin server".to_string(),
            username_prefix: String::new(),
            replace_username_spaces: true,
            authentication: BedrockAuthenticationConfig::default(),
            nethernet: NetherNetConfig::default(),
            skins: BedrockSkinsConfig::default(),
            chunk_caching: true,
            packet_limiter: PacketLimiterConfig::default(),
        }
    }
}
