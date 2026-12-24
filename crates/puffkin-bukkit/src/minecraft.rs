//! Mojang's server jar, for plugins that use Minecraft's own classes and for the English texts.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
};

use pumpkin_data::packet::CURRENT_MC_VERSION;
use serde::{Deserialize, de::DeserializeOwned};
use sha1::{Digest, Sha1};
use soulshale_plugin_host::ServerJar;
use tokio::runtime::Handle;
use tracing::info;

use crate::install::{FOLDER, fetch, hex};

const VERSIONS: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";

#[derive(Deserialize)]
struct Versions {
    versions: Vec<Version>,
}

#[derive(Deserialize)]
struct Version {
    id: String,
    url: String,
}

#[derive(Deserialize)]
struct Details {
    downloads: Downloads,
}

#[derive(Deserialize)]
struct Downloads {
    server: Download,
}

#[derive(Deserialize)]
struct Download {
    url: String,
    sha1: String,
}

/// The jar in the layer's folder, downloaded when the layer first asks for it. `None` when it is
/// missing and `download` forbids that.
pub fn server_jar(plugins: &Path, download: bool, runtime: Handle) -> Option<ServerJar> {
    let jar = plugins
        .join(FOLDER)
        .join("minecraft")
        .join(format!("server-{CURRENT_MC_VERSION}.jar"));
    if !download && !jar.is_file() {
        return None;
    }
    // Several threads ask at once, and after a failure again and again
    let result = OnceLock::new();
    Some(ServerJar(Arc::new(move || {
        result
            .get_or_init(|| ensure(&jar, &runtime).map(|()| jar.clone()))
            .clone()
    })))
}

fn ensure(jar: &PathBuf, runtime: &Handle) -> Result<(), String> {
    if jar.is_file() {
        return Ok(());
    }
    info!("Downloading Mojang's server jar {CURRENT_MC_VERSION} for the Bukkit plugins");
    let bytes = runtime.block_on(download())?;
    let folder = jar.parent().ok_or("the jar has no folder")?;
    // Moved into place when complete, so a jar that is there is a whole one
    let part = jar.with_extension("part");
    fs::create_dir_all(folder)
        .and_then(|()| fs::write(&part, bytes))
        .and_then(|()| fs::rename(&part, jar))
        .map_err(|e| format!("cannot write {}: {e}", jar.display()))
}

async fn download() -> Result<Vec<u8>, String> {
    let version = CURRENT_MC_VERSION.to_string();
    let versions: Versions = fetch_json(VERSIONS).await?;
    let version = versions
        .versions
        .into_iter()
        .find(|v| v.id == version)
        .ok_or_else(|| format!("Mojang lists no version {version}"))?;
    let details: Details = fetch_json(&version.url).await?;
    let server = details.downloads.server;
    let bytes = fetch(&server.url).await?;
    if hex(Sha1::digest(&bytes)) == server.sha1 {
        Ok(bytes)
    } else {
        Err(format!("{} has the wrong SHA-1", server.url))
    }
}

async fn fetch_json<T: DeserializeOwned>(url: &str) -> Result<T, String> {
    serde_json::from_slice(&fetch(url).await?).map_err(|e| format!("{url}: {e}"))
}
