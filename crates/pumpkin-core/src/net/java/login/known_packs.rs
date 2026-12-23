#[allow(clippy::wildcard_imports)]
use super::*;

/// The registries whose tags clients of `version` get.
#[must_use]
pub fn synced_tags(
    version: pumpkin_util::version::JavaMinecraftVersion,
) -> Vec<pumpkin_data::tag::RegistryKey> {
    pumpkin_data::tag::RegistryKey::NETWORK_KEYS
        .iter()
        .copied()
        .filter(|key| {
            pumpkin_data::tag::get_registry_key_tags(version, *key)
                .is_some_and(|tags| !tags.is_empty())
        })
        .collect()
}

impl PendingConnection {
    /// Registries and tags are sent in the 26.3 format; for older clients the multiversion
    /// plugin rewrites them in `JavaConnectionPacketSentEvent`.
    pub async fn handle_known_packs(&mut self, server: &Server) {
        let version = CURRENT_MC_VERSION;
        let synced = server.datapack_manager.get_all_synced_registries();
        for reg in &synced {
            self.send_packet_now(&CRegistryData::new(&reg.registry_id, &reg.registry_entries))
                .await;
        }
        self.send_packet_now(&CUpdateTags::new(&synced_tags(version)))
            .await;
        self.finish_config_sent = true;
        self.send_packet_now(&CFinishConfig).await;
    }
}
