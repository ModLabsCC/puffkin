//! Installs the Open Bukkit Layer into the plugins folder.

use std::{
    fmt::Write as _,
    fs,
    io::{self, Read},
    path::{Component, Path, PathBuf},
    time::Duration,
};

use sha2::{Digest, Sha256};
use tracing::info;

/// The release this host is made for.
const VERSION: &str = "0.1.52";
const RELEASES: &str = "https://github.com/hthoene/open-bukkit-layer/releases/download";
/// The layer's folder, in the release and in the plugins folder.
pub const FOLDER: &str = "openbukkit";
/// Names the version this host installed. A layer without it is the admin's own and stays as it is.
const MARKER: &str = ".installed-by-puffkin";
/// The marker's name from before Blazekin became Puffkin.
const FORMER_MARKER: &str = ".installed-by-blazekin";
const MAX_DOWNLOAD: usize = 256 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_mins(5);

/// The release's target name and SHA-256 for this platform.
const fn release() -> Option<(&'static str, &'static str)> {
    if cfg!(all(
        target_os = "linux",
        target_env = "gnu",
        target_arch = "x86_64"
    )) {
        Some((
            "x86_64-unknown-linux-gnu",
            "afae50afdbca367133e99eb5201ad5407a4f88225c9a4c397bdb0324ec151014",
        ))
    } else if cfg!(all(
        target_os = "linux",
        target_env = "gnu",
        target_arch = "aarch64"
    )) {
        Some((
            "aarch64-unknown-linux-gnu",
            "8a5858051779f8ab0db2402d77cfacb9228de74a88aa8660d9e3a8a65dba9843",
        ))
    } else if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        Some((
            "x86_64-pc-windows-msvc",
            "dc098acb4c0a8349cf4265e9639d7f8336d01c3c78999d36dec36236c40b256e",
        ))
    } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
        Some((
            "x86_64-apple-darwin",
            "45664bbc1178233711f44d3b38d3574b8e2c915a0d4f41e1f6f051f2ad9179d3",
        ))
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some((
            "aarch64-apple-darwin",
            "5874950b4af7372116a2eabaab84258f41ba247ed7828824e54b29cd26556b69",
        ))
    } else {
        None
    }
}

/// The version this host installed into the layer's folder.
fn installed_version(layer: &Path) -> Option<String> {
    [MARKER, FORMER_MARKER]
        .iter()
        .find_map(|marker| fs::read_to_string(layer.join(marker)).ok())
}

/// Makes sure the layer is in `plugins`, downloading it when `download` allows.
pub async fn ensure(plugins: &Path, download: bool) -> Result<(), String> {
    let layer = plugins.join(FOLDER);
    let installed = installed_version(&layer);
    let present = layer.join("plugin.toml").is_file();
    if present && installed.as_deref().is_none_or(|v| v.trim() == VERSION) {
        return Ok(());
    }
    if !download {
        // An older layer still runs, a missing one can't
        return if present {
            Ok(())
        } else {
            Err(format!(
                "the Open Bukkit Layer is not in {} and plugins.bukkit.download_layer is off",
                layer.display()
            ))
        };
    }
    let (target, hash) =
        release().ok_or("the Open Bukkit Layer has no release for this platform")?;
    let url = format!("{RELEASES}/v{VERSION}/openbukkit-{VERSION}-{target}.tar.gz");
    info!("Downloading the Open Bukkit Layer {VERSION} for the Bukkit plugins");
    let archive = fetch(&url).await?;
    let plugins = plugins.to_owned();
    tokio::task::spawn_blocking(move || {
        verify(&archive, hash)?;
        unpack(&archive, &plugins).map_err(|e| format!("cannot unpack the layer: {e}"))
    })
    .await
    .map_err(|e| e.to_string())?
}

pub async fn fetch(url: &str) -> Result<Vec<u8>, String> {
    let failed = |e: reqwest::Error| format!("{url}: {e}");
    let client = reqwest::Client::builder()
        .user_agent("Puffkin")
        .timeout(TIMEOUT)
        .build()
        .map_err(failed)?;
    let mut response = client
        .get(url)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(failed)?;
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(failed)? {
        if body.len() + chunk.len() > MAX_DOWNLOAD {
            return Err(format!("{url}: the file is too large"));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

pub fn hex(hash: impl AsRef<[u8]>) -> String {
    let mut text = String::new();
    for byte in hash.as_ref() {
        let _ = write!(text, "{byte:02x}");
    }
    text
}

fn verify(archive: &[u8], expected: &str) -> Result<(), String> {
    let actual = hex(Sha256::digest(archive));
    if actual == expected {
        Ok(())
    } else {
        Err(format!(
            "the downloaded layer has the SHA-256 {actual}, expected {expected}"
        ))
    }
}

/// Replaces the release's files in the layer's folder. Its settings, libraries and Java runtime
/// are not part of a release and stay.
fn unpack(archive: &[u8], plugins: &Path) -> io::Result<()> {
    let layer = plugins.join(FOLDER);
    fs::create_dir_all(&layer)?;
    // Without its manifest an unpack that was cut short counts as not installed
    let manifest = layer.join("plugin.toml");
    match fs::remove_file(&manifest) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let mut description = Vec::new();
    for entry in tar::Archive::new(flate2::read::GzDecoder::new(archive)).entries()? {
        let mut entry = entry?;
        let path = entry.path()?.into_owned();
        let Some(path) = inside(&path) else {
            let path = path.display();
            return Err(io::Error::other(format!("unexpected file {path}")));
        };
        if path == Path::new("plugin.toml") {
            entry.read_to_end(&mut description)?;
        } else if entry.header().entry_type().is_dir() {
            fs::create_dir_all(layer.join(path))?;
        } else if entry.header().entry_type().is_file() {
            let target = layer.join(path);
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            io::copy(&mut entry, &mut fs::File::create(target)?)?;
        }
    }
    fs::write(layer.join(MARKER), VERSION)?;
    fs::write(manifest, description)
}

/// The path below the release's folder; `None` for one that leads elsewhere.
fn inside(path: &Path) -> Option<PathBuf> {
    let path = path.strip_prefix(FOLDER).ok()?;
    path.components()
        .all(|part| matches!(part, Component::Normal(_)))
        .then(|| path.to_owned())
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "a test may panic")]
mod tests {
    use super::*;

    fn release_with(files: &[(&str, &str)]) -> Vec<u8> {
        let gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        let mut builder = tar::Builder::new(gzip);
        for (path, text) in files {
            let mut header = tar::Header::new_gnu();
            // Set by hand: `set_path` refuses the paths a hostile archive has
            header.as_mut_bytes()[..path.len()].copy_from_slice(path.as_bytes());
            header.set_size(text.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            builder.append(&header, text.as_bytes()).unwrap();
        }
        builder.into_inner().unwrap().finish().unwrap()
    }

    #[test]
    fn an_update_keeps_the_settings() {
        let plugins = tempfile::tempdir().unwrap();
        let layer = plugins.path().join(FOLDER);
        fs::create_dir_all(&layer).unwrap();
        fs::write(layer.join("config.toml"), "mine").unwrap();
        fs::write(layer.join("plugin.toml"), "old").unwrap();
        let archive = release_with(&[
            ("openbukkit/plugin.toml", "new"),
            ("openbukkit/compat/a.jar", "a"),
        ]);
        unpack(&archive, plugins.path()).unwrap();
        let read = |name: &str| fs::read_to_string(layer.join(name)).unwrap();
        assert_eq!(read("config.toml"), "mine");
        assert_eq!(read("plugin.toml"), "new");
        assert_eq!(read("compat/a.jar"), "a");
        assert_eq!(read(MARKER), VERSION);
    }

    #[test]
    fn a_layer_from_before_the_renaming_is_still_known() {
        let layer = tempfile::tempdir().unwrap();
        assert_eq!(installed_version(layer.path()), None);
        fs::write(layer.path().join(FORMER_MARKER), "old").unwrap();
        assert_eq!(installed_version(layer.path()).as_deref(), Some("old"));
        fs::write(layer.path().join(MARKER), "new").unwrap();
        assert_eq!(installed_version(layer.path()).as_deref(), Some("new"));
    }

    #[test]
    fn files_outside_the_folder_are_refused() {
        for path in ["openbukkit/../evil", "evil", "/openbukkit/evil"] {
            let plugins = tempfile::tempdir().unwrap();
            let archive = release_with(&[("openbukkit/plugin.toml", "new"), (path, "x")]);
            assert!(unpack(&archive, plugins.path()).is_err(), "{path}");
            assert!(!plugins.path().join("openbukkit/plugin.toml").exists());
        }
    }

    #[test]
    fn a_changed_download_is_refused() {
        let empty = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        assert!(verify(b"", empty).is_ok());
        assert!(verify(b"x", empty).is_err());
    }
}
