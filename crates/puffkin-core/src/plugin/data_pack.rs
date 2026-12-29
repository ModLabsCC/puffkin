//! Data packs that come inside a plugin file.

use std::{
    fs,
    io::{self, Cursor, Read},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use thiserror::Error;
use tracing::{error, warn};
use zip::ZipArchive;

use super::{PendingLibrary, PluginManager};
use crate::{data::datapack::DatapackManager, server::Server};

const PACK_DIR: &str = "cache/data_packs";
const MAX_FILES: usize = 65_536;
const MAX_SIZE: u64 = 256 * 1024 * 1024;

#[derive(Error, Debug)]
enum PluginPackError {
    #[error(transparent)]
    Zip(#[from] zip::result::ZipError),
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("it has more than {MAX_FILES} files")]
    TooManyFiles,
    #[error("it is larger than {} MiB unpacked", MAX_SIZE / 1024 / 1024)]
    TooLarge,
    #[error("the path of file {0} leads out of the pack")]
    UnsafePath(usize),
}

/// The unpacked data pack of a plugin. Its files go when the plugin does.
#[derive(Debug)]
pub struct PluginPack {
    pub plugin: String,
    pub path: PathBuf,
}

impl PluginPack {
    fn unpack(plugin_dir: &Path, plugin: String, zip: &[u8]) -> Result<Self, PluginPackError> {
        // A new folder each time: a plugin may be loaded again before its old copy is gone
        static NEXT_FOLDER: AtomicU64 = AtomicU64::new(0);

        let mut archive = ZipArchive::new(Cursor::new(zip))?;
        if archive.len() > MAX_FILES {
            return Err(PluginPackError::TooManyFiles);
        }
        let folder = NEXT_FOLDER.fetch_add(1, Ordering::Relaxed).to_string();
        let pack = Self {
            plugin,
            path: plugin_dir.join(PACK_DIR).join(folder),
        };
        fs::create_dir_all(&pack.path)?;
        let mut left = MAX_SIZE;
        for index in 0..archive.len() {
            let mut file = archive.by_index(index)?;
            let Some(name) = file.enclosed_name() else {
                return Err(PluginPackError::UnsafePath(index));
            };
            let target = pack.path.join(name);
            if file.is_dir() {
                fs::create_dir_all(target)?;
                continue;
            }
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            // The size in the header can be wrong, so count what comes out
            let mut contents = (&mut file).take(left + 1);
            let written = io::copy(&mut contents, &mut fs::File::create(target)?)?;
            left = left.checked_sub(written).ok_or(PluginPackError::TooLarge)?;
        }
        Ok(pack)
    }
}

impl Drop for PluginPack {
    fn drop(&mut self) {
        remove_dir(&self.path);
    }
}

fn remove_dir(path: &Path) {
    if let Err(error) = fs::remove_dir_all(path)
        && error.kind() != io::ErrorKind::NotFound
    {
        warn!("Could not remove {}: {error}", path.display());
    }
}

/// Removes the packs a server that did not stop properly left behind.
pub(super) fn clear_unpacked(plugin_dir: &Path) {
    remove_dir(&plugin_dir.join(PACK_DIR));
}

impl PendingLibrary {
    /// Unpacks the data pack in the plugin file at `path`, for the next time the packs load.
    /// The plugin runs without a broken one.
    pub(super) async fn unpack_data_pack(
        &mut self,
        path: &Path,
        plugin: &str,
        data_packs: &DatapackManager,
    ) {
        let Some(zip) = self.zipped_data_pack.take() else {
            return;
        };
        let plugin_dir = path.parent().unwrap_or_else(|| Path::new("")).to_owned();
        let name = plugin.to_owned();
        let unpacked =
            tokio::task::spawn_blocking(move || PluginPack::unpack(&plugin_dir, name, &zip)).await;
        match unpacked {
            Ok(Ok(pack)) => {
                let pack = Arc::new(pack);
                data_packs.add_plugin_pack(&pack);
                self.data_pack = Some(pack);
            }
            Ok(Err(error)) => error!("Cannot use the data pack of plugin \"{plugin}\": {error}"),
            Err(error) => error!("Unpacking the data pack of plugin \"{plugin}\": {error}"),
        }
    }
}

impl PluginManager {
    /// Loads the data packs again if plugins brought or took some since the last time.
    pub(super) async fn sync_data_packs(server: &Arc<Server>) {
        if server.stop_token.is_cancelled() || !server.datapack_manager.plugin_packs_changed() {
            return;
        }
        let server = Arc::clone(server);
        if let Err(error) = tokio::task::spawn_blocking(move || server.reload_datapacks()).await {
            error!("Reloading the data packs panicked: {error}");
        }
    }

    /// Takes the data pack of load `token` off the server.
    pub(super) async fn release_data_pack(&self, token: u64, server: &Arc<Server>) {
        let pack = self
            .plugins
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter_mut()
            .find(|p| p.token == token)
            .and_then(|p| p.data_pack.take());
        drop(pack);
        Self::sync_data_packs(server).await;
    }
}
