use puffkin_data::{
    packet::{CURRENT_MC_VERSION, LOWEST_SUPPORTED_MC_VERSION},
    translation,
};
use puffkin_protocol::{ConnectionState, java::server::handshake::SHandShake};
use puffkin_util::{text::TextComponent, version::JavaMinecraftVersion};
use tracing::debug;

use crate::{net::java::pending::PendingConnection, server::Server};
use std::sync::Arc;

impl PendingConnection {
    pub async fn handle_handshake(&mut self, server: &Arc<Server>, handshake: SHandShake) {
        let version = handshake.protocol_version.0 as u32;
        self.server_address = handshake.server_address.to_string();
        self.server_port = handshake.server_port;
        self.set_version(JavaMinecraftVersion::from_protocol(version), server);

        debug!("Handshake: next state is {:?}", &handshake.next_state);
        self.connection_state.store(handshake.next_state);
        if handshake.next_state == ConnectionState::Transfer
            && !server.basic_config.accepts_transfers
        {
            self.kick(TextComponent::translate_cross(
                translation::java::MULTIPLAYER_DISCONNECT_TRANSFERS_DISABLED,
                translation::java::MULTIPLAYER_DISCONNECT_TRANSFERS_DISABLED,
                [],
            ))
            .await;
            return;
        }
        if self.connection_state.load() != ConnectionState::Status
            && let Some(reason) = refuses_protocol(server, version)
        {
            self.kick(reason).await;
        }
    }

    pub(super) fn set_version(&mut self, version: JavaMinecraftVersion, server: &Server) {
        self.version.store(version);
        self.translated_by_plugin = is_translated_by_plugin(server, version);
    }
}

/// Whether a plugin converts the packets of clients with this version, and not the server.
pub(super) fn is_translated_by_plugin(server: &Server, version: JavaMinecraftVersion) -> bool {
    version != CURRENT_MC_VERSION && server.plugin_manager.java_versions.is_registered(version)
}

/// Why clients with this protocol version cannot join, if they cannot.
pub(super) fn refuses_protocol(server: &Server, protocol: u32) -> Option<TextComponent> {
    let versions = &server.plugin_manager.java_versions;
    if versions.admits_protocol(protocol) {
        return None;
    }
    if protocol < LOWEST_SUPPORTED_MC_VERSION.protocol_version() as u32 {
        Some(TextComponent::translate_cross(
            translation::java::MULTIPLAYER_DISCONNECT_OUTDATED_CLIENT,
            translation::bedrock::DISCONNECTIONSCREEN_OUTDATEDCLIENT,
            [TextComponent::text(CURRENT_MC_VERSION.to_string())],
        ))
    } else if protocol > CURRENT_MC_VERSION.protocol_version() as u32 {
        Some(TextComponent::translate_cross(
            translation::java::MULTIPLAYER_DISCONNECT_OUTDATED_SERVER,
            translation::bedrock::DISCONNECTIONSCREEN_OUTDATEDSERVER,
            [TextComponent::text(CURRENT_MC_VERSION.to_string())],
        ))
    } else {
        None
    }
}
