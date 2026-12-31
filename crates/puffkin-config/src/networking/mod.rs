use management::ManagementServerConfig;
use proxy::ProxyConfig;
use query::QueryConfig;
use serde::{Deserialize, Serialize};

use crate::LANBroadcastConfig;
use bedrock::BedrockConfig;
use java::JavaConfig;
use voice_chat::VoiceChatConfig;

/// Authentication configuration.
pub mod auth;
/// Bedrock protocol networking configuration.
pub mod bedrock;
/// Packet compression configuration.
pub mod compression;
/// Java protocol networking configuration.
pub mod java;
/// LAN broadcast discovery configuration.
pub mod lan_broadcast;
/// Management server (MSMP) configuration.
pub mod management;
/// Reverse proxy and BungeeCord/Velocity configuration.
pub mod proxy;
/// GS4 Query protocol configuration.
pub mod query;
/// Simple Voice Chat configuration.
pub mod voice_chat;

/// Packet limiter configuration.
pub mod packet_limiter;
pub use packet_limiter::PacketLimiterConfig;

/// Book size limit configuration.
pub mod book_size;
pub use book_size::BookSizeConfig;

/// Seamless transfer configuration.
pub mod seamless_transfer;
pub use seamless_transfer::SeamlessTransferConfig;

/// Reads and writes an optional value as a string that is empty when unset.
mod optional_string {
    use serde::{Deserialize, Deserializer, Serializer, de};
    use std::{fmt::Display, str::FromStr};

    pub fn from_toml<'de, T: FromStr<Err: Display>>(
        ctx: &mut toml_spanner::Context<'de>,
        item: &toml_spanner::Item<'de>,
    ) -> Result<Option<T>, toml_spanner::Failed> {
        parse(item.require_string(ctx)?).map_err(|error| ctx.report_custom_error(error, item))
    }

    #[expect(
        clippy::ref_option,
        reason = "serde passes the configured field by reference"
    )]
    pub fn serialize<T: Display, S: Serializer>(
        value: &Option<T>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        match value {
            Some(value) => serializer.collect_str(value),
            None => serializer.serialize_str(""),
        }
    }

    pub fn deserialize<'de, T: FromStr<Err: Display>, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<T>, D::Error> {
        parse(&String::deserialize(deserializer)?).map_err(de::Error::custom)
    }

    fn parse<T: FromStr>(value: &str) -> Result<Option<T>, T::Err> {
        let value = value.trim();
        if value.is_empty() {
            Ok(None)
        } else {
            value.parse().map(Some)
        }
    }
}

/// Configuration for server networking features.
///
/// Covers authentication, query, management protocol, proxying, packet compression,
/// and LAN broadcast behaviour.
#[derive(Deserialize, Serialize, Default, toml_spanner::Toml)]
#[serde(default)]
#[toml(ignore_unknown_fields, recoverable)]
pub struct NetworkingConfig {
    /// Query protocol settings for server status requests.
    #[toml(default = Self::default().query)]
    pub query: QueryConfig,
    /// Management server (MSMP) configuration.
    #[toml(default = Self::default().management)]
    pub management: ManagementServerConfig,
    /// Proxy-related networking settings.
    #[toml(default = Self::default().proxy)]
    pub proxy: ProxyConfig,
    /// LAN broadcast settings.
    #[toml(default = Self::default().lan_broadcast)]
    pub lan_broadcast: LANBroadcastConfig,
    /// Java Edition configuration settings.
    #[toml(default = Self::default().java, with = java)]
    pub java: JavaConfig,
    /// Bedrock Edition configuration settings.
    #[toml(default = Self::default().bedrock)]
    pub bedrock: BedrockConfig,
    /// Simple Voice Chat configuration settings.
    #[toml(default = Self::default().voice_chat)]
    pub voice_chat: VoiceChatConfig,
}
