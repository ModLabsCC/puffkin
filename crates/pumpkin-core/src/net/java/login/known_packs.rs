#[allow(clippy::wildcard_imports)]
use super::*;

const RELOAD_POLL_INTERVAL: std::time::Duration = std::time::Duration::from_millis(50);

impl PendingConnection {
    /// Registries and tags are sent in the 26.3 format; for older clients the multiversion
    /// plugin rewrites them in `JavaConnectionPacketSentEvent`.
    pub async fn handle_known_packs(&mut self, server: &Server) {
        // Waiting for a reload on its lock would block the other tasks of this worker.
        let (synced, tags) = loop {
            if let Some(loaded) = server.synced_registries_and_tags() {
                break loaded;
            }
            tokio::time::sleep(RELOAD_POLL_INTERVAL).await;
        };
        for reg in synced.registries() {
            self.send_packet_now(&CRegistryData::new(&reg.registry_id, &reg.registry_entries))
                .await;
        }
        self.send_packet_now(&CUpdateTags::new(&tags)).await;
        self.finish_config_sent = true;
        self.send_packet_now(&CFinishConfig).await;
    }
}
