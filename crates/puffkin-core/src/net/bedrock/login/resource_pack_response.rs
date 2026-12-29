#[allow(clippy::wildcard_imports)]
use super::*;
use bytes::Bytes;
use puffkin_config::resource_pack::BedrockPack;
use tracing::{error, warn};

use crate::net::remote_packs::{RemoteBedrockPack, download_pack};

const BEDROCK_PACK_CHUNK_SIZE: u32 = 1024 * 1024;

fn resolve_pack_path(pack: &BedrockPack) -> Option<std::path::PathBuf> {
    pack.path.as_ref().map_or_else(
        || {
            let candidates = [
                format!("resource_packs/{}_{}.zip", pack.uuid, pack.version),
                format!("resource_packs/{}_{}.mcpack", pack.uuid, pack.version),
                format!("resource_packs/{}.zip", pack.uuid),
                format!("resource_packs/{}.mcpack", pack.uuid),
            ];
            candidates
                .into_iter()
                .map(std::path::PathBuf::from)
                .find(|p| p.is_file())
        },
        |path| path.is_file().then(|| path.clone()),
    )
}

/// The file of a pack, for a client that does not download it itself.
async fn read_pack(offered: &RemoteBedrockPack) -> Option<Bytes> {
    let id = offered.pack.uuid;
    if let Some(path) = resolve_pack_path(&offered.pack) {
        return tokio::fs::read(&path)
            .await
            .inspect_err(|err| error!("Failed to read resource pack {}: {err}", path.display()))
            .ok()
            .map(Bytes::from);
    }
    let url = if offered.mirror_url.is_empty() {
        &offered.pack.download_url
    } else {
        &offered.mirror_url
    };
    if url.is_empty() {
        warn!("The file of the Bedrock resource pack {id} is missing");
        return None;
    }
    download_pack(url)
        .await
        .inspect_err(|err| warn!("Failed to download the Bedrock resource pack {id}: {err}"))
        .ok()
        .map(Bytes::from)
}

impl BedrockClient {
    pub async fn handle_resource_pack_response(
        self: &Arc<Self>,
        packet: SResourcePackClientResponse,
        server: &Arc<Server>,
    ) {
        // TODO: warn & ignore if the player is already spawned in

        match packet.response {
            SResourcePackClientResponse::STATUS_REFUSED => {
                debug!("Bedrock: SResourcePackResponse::STATUS_REFUSED");
                self.kick(
                    DisconnectReason::ResourcePackProblem,
                    "You must accept resource packs to join this server.".into(),
                )
                .await;
            }
            SResourcePackClientResponse::STATUS_SEND_PACKS => {
                debug!(
                    "Bedrock: SResourcePackResponse::STATUS_SEND_PACKS for {} packs: {:?}",
                    packet.pack_ids.len(),
                    packet.pack_ids
                );
                self.handle_status_send_packs(&packet.pack_ids).await;
            }
            SResourcePackClientResponse::STATUS_HAVE_ALL_PACKS => {
                debug!("Bedrock: SResourcePackResponse::STATUS_HAVE_ALL_PACKS");
                let offered = self.offered_packs.load_full();
                let resource_packs = offered.packs.iter().map(|offered| PackInstanceId {
                    pack_id: offered.pack.uuid.to_string(),
                    version: offered.pack.version.clone(),
                    sub_pack_name: String::new(),
                });
                let mut resource_packs: Vec<_> = resource_packs.collect();
                // The first pack wins, so those of the server can change the built-in one
                resource_packs.extend(self.built_in_pack.load_full().map(|pack| PackInstanceId {
                    pack_id: pack.id.to_string(),
                    version: BuiltInPack::VERSION.into(),
                    sub_pack_name: String::new(),
                }));

                self.enqueue_client_packet(&CResourcePackStackPacket {
                    texture_pack_required: offered.required,
                    texture_pack_list: resource_packs,
                    base_game_version: CURRENT_BEDROCK_MC_VERSION.to_string(),
                    experiments: Experiments {
                        toggles: Vec::new(),
                        experiments_ever_toggled: false,
                    },
                    editor_pack_types: CResourcePackStackPacket::EDITOR_PACK_NONE,
                })
                .await;
            }
            SResourcePackClientResponse::STATUS_COMPLETED => {
                debug!("Bedrock: SResourcePackResponse::STATUS_COMPLETED");
                let player = self.player.load_full();
                if let Some(player) = player.as_ref() {
                    player
                        .world()
                        .spawn_bedrock_player(&server.basic_config, player.clone(), server)
                        .await;
                } else {
                    error!(
                        "Got SResourcePackResponse::STATUS_COMPLETED before authentication was completed."
                    );
                    self.kick(DisconnectReason::Disconnected, String::new())
                        .await;
                }
            }
            _ => {
                error!("Bedrock: SResourcePackResponse bad response type");
                self.kick(DisconnectReason::Disconnected, String::new())
                    .await;
            }
        }
    }

    async fn handle_status_send_packs(self: &Arc<Self>, pack_ids: &[String]) {
        let offered = self.offered_packs.load_full();
        let mut seen = std::collections::HashSet::new();
        for requested_id in pack_ids {
            if !seen.insert(requested_id.to_ascii_lowercase()) {
                continue;
            }
            let is_requested = |id: Uuid, version: &str| {
                id.to_string().eq_ignore_ascii_case(requested_id)
                    || format!("{id}_{version}").eq_ignore_ascii_case(requested_id)
            };
            let built_in_pack = self.built_in_pack.load_full();
            if let Some(pack) =
                built_in_pack.filter(|pack| is_requested(pack.id, BuiltInPack::VERSION))
            {
                self.stream_pack(
                    requested_id,
                    pack.id,
                    BuiltInPack::VERSION,
                    CResourcePackDataInfo::TYPE_RESOURCES,
                    pack.data.clone(),
                )
                .await;
                continue;
            }
            let mut packs = offered.packs.iter();
            let Some(requested) = packs.find(|offered| {
                let pack = &offered.pack;
                is_requested(pack.uuid, &pack.version)
            }) else {
                warn!(
                    "Bedrock: Client requested unknown resource pack: {}",
                    requested_id
                );
                if offered.required {
                    self.kick(
                        DisconnectReason::ResourcePackProblem,
                        "Requested resource pack not found on server.".into(),
                    )
                    .await;
                    return;
                }
                continue;
            };
            let pack = &requested.pack;

            let already_staged = self
                .streaming_packs
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .contains_key(&pack.uuid.to_string());
            if already_staged {
                continue;
            }

            let Some(data) = read_pack(requested).await else {
                if offered.required {
                    self.kick(
                        DisconnectReason::ResourcePackProblem,
                        "Required resource pack not found on server.".into(),
                    )
                    .await;
                    return;
                }
                continue;
            };
            let pack_type = if pack.addon_pack {
                CResourcePackDataInfo::TYPE_ADDON
            } else {
                CResourcePackDataInfo::TYPE_RESOURCES
            };
            self.stream_pack(requested_id, pack.uuid, &pack.version, pack_type, data)
                .await;
        }
    }

    /// Keeps the pack for the requests of its chunks and tells the client about them.
    async fn stream_pack(
        &self,
        requested_id: &str,
        id: Uuid,
        version: &str,
        pack_type: u8,
        data: Bytes,
    ) {
        let file_hash = Sha256::digest(&data).to_vec();
        let total_size = data.len() as u64;
        let chunk_count = total_size.div_ceil(u64::from(BEDROCK_PACK_CHUNK_SIZE)) as u32;

        let streaming_pack = BedrockStreamingPack {
            pack_id: requested_id.to_string(),
            chunk_size: BEDROCK_PACK_CHUNK_SIZE,
            chunk_count,
            total_size,
            data,
        };

        {
            let mut lock = self
                .streaming_packs
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            lock.insert(requested_id.to_string(), streaming_pack.clone());
            lock.insert(id.to_string(), streaming_pack.clone());
            lock.insert(format!("{id}_{version}"), streaming_pack);
        };

        self.enqueue_client_packet(&CResourcePackDataInfo {
            pack_id: requested_id.to_string(),
            max_chunk_size: BEDROCK_PACK_CHUNK_SIZE,
            chunk_count,
            compressed_pack_size: total_size,
            file_hash,
            is_premium: false,
            pack_type,
        })
        .await;
    }

    pub async fn handle_resource_pack_chunk_request(
        &self,
        packet: SResourcePackChunkRequest,
        _server: &Arc<Server>,
    ) {
        debug!(
            "Bedrock: SResourcePackChunkRequest for pack {} chunk {}",
            packet.pack_id, packet.chunk_index
        );
        let streaming_pack = {
            let guard = self
                .streaming_packs
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.get(&packet.pack_id).cloned()
        };

        let Some(pack) = streaming_pack else {
            warn!(
                "Bedrock: Received chunk request for unknown or unqueued pack {}",
                packet.pack_id
            );
            return;
        };

        let offset = u64::from(packet.chunk_index) * u64::from(pack.chunk_size);
        if offset >= pack.total_size && pack.total_size > 0 {
            warn!(
                "Bedrock: Chunk request out of bounds: chunk {} offset {} size {}",
                packet.chunk_index, offset, pack.total_size
            );
            return;
        }

        let start = offset as usize;
        let end = (start + pack.chunk_size as usize).min(pack.data.len());
        let chunk_data = pack.data[start..end].to_vec();

        self.enqueue_client_packet(&CResourcePackChunkData {
            pack_id: packet.pack_id,
            chunk_index: packet.chunk_index,
            data_offset: offset,
            data: chunk_data,
        })
        .await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn resolve_pack_path_custom_file() {
        let temp_dir = tempfile::tempdir().unwrap();
        let pack_file = temp_dir.path().join("test_pack.zip");
        std::fs::write(&pack_file, b"test content").unwrap();

        let pack = BedrockPack {
            uuid: Uuid::new_v4(),
            version: "1.0.0".to_string(),
            size: 12,
            download_url: String::new(),
            path: Some(pack_file.clone()),
            content_key: String::new(),
            sub_pack_name: String::new(),
            content_id: String::new(),
            has_scripts: false,
            addon_pack: false,
            rtx_enabled: false,
        };

        let resolved = resolve_pack_path(&pack);
        assert_eq!(resolved, Some(pack_file));
    }

    #[test]
    fn resolve_pack_path_missing_file_returns_none() {
        let pack = BedrockPack {
            uuid: Uuid::new_v4(),
            version: "1.0.0".to_string(),
            size: 0,
            download_url: String::new(),
            path: Some(std::path::PathBuf::from("non_existent_dir/no_pack.zip")),
            content_key: String::new(),
            sub_pack_name: String::new(),
            content_id: String::new(),
            has_scripts: false,
            addon_pack: false,
            rtx_enabled: false,
        };

        assert_eq!(resolve_pack_path(&pack), None);
    }
}
