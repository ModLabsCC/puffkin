use arc_swap::ArcSwap;
use puffkin_data::{packet::CURRENT_MC_VERSION, translation};
use puffkin_protocol::{
    ConnectionState, Label, Link, LinkType,
    java::client::{
        config::{
            CConfigAddResourcePack, CConfigRemoveResourcePack, CConfigServerLinks, CFeatureFlags,
            CFinishConfig, CKnownPacks, CRegistryData, CStoreCookie as CConfigStoreCookie,
            CUpdateTags,
        },
        login::{
            CApplyOptions, CEncryptionRequest, CLoginCookieRequest, CLoginSuccess, CSetCompression,
            FLAG_COMPRESSION, FLAG_ENCRYPTION,
        },
    },
    java::server::login::{
        SEncryptionResponse, SLoginCookieResponse, SLoginPluginResponse, SLoginStart,
    },
};
use puffkin_util::text::TextComponent;
use std::sync::Arc;
use tracing::debug;

use crate::{
    net::{
        EncryptionError, GameProfile, PacketHandlerResult,
        authentication::{self, AuthError},
        is_valid_player_name,
        java::{
            client_packs::{PACK_COOKIE, PackChanges, read_pack_cookie},
            pending::PendingConnection,
        },
        offline_uuid,
        proxy::{bungeecord, velocity, vine},
    },
    server::{
        Server,
        session_key_exchange::{SERVER_NAME, SessionKeyExchange, StreamKeys},
    },
};

pub mod cookie_response;
pub mod encryption_response;
pub mod known_packs;
pub mod login_acknowledged;
pub mod login_start;
pub mod plugin_response;

pub(crate) use encryption_response::pre_login;

#[cfg(test)]
pub(crate) mod tests;
