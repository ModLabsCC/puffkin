//! Images for the terrain tools that every player gets from the server.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use puffkin_protocol::{java::client::play::CCustomPayload, ser::NetworkWriteExt};
use tracing::warn;

use crate::{context::Context, wire::write_bytes};

const FOLDER: &str = "axiom/heightmaps";
/// `ServerHeightmaps.load`.
const MAX_SIZE: u64 = 2_000_000;

/// How files of the formats start that the client reads: PNG, JPEG, GIF and BMP.
const FORMATS: [&[u8]; 4] = [b"\x89PNG\r\n\x1a\n", b"\xFF\xD8\xFF", b"GIF8", b"BM"];

/// `ServerHeightmaps.sendTo`.
pub fn send_all(context: Context) {
    let player = context.player.clone();
    context.server.runtime.spawn_blocking(move || {
        for path in images() {
            match packet(&path) {
                Ok(Some(data)) => player.try_send_client_packet(&CCustomPayload::new(
                    "axiom:add_server_heightmap",
                    &data,
                )),
                Ok(None) => {}
                Err(error) => warn!("Failed to read heightmap {}: {error}", path.display()),
            }
        }
    });
}

fn images() -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(FOLDER) else {
        return Vec::new();
    };
    let mut paths: Vec<_> = entries
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.is_file())
        .collect();
    paths.sort();
    paths
}

/// `None` for files that aren't images.
fn packet(path: &Path) -> io::Result<Option<Vec<u8>>> {
    let size = fs::metadata(path)?.len();
    if size > MAX_SIZE {
        return Err(io::Error::other(format!(
            "it has {size} bytes, the limit is {MAX_SIZE}"
        )));
    }
    let image = fs::read(path)?;
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return Ok(None);
    };
    if !FORMATS.iter().any(|start| image.starts_with(start)) {
        return Ok(None);
    }
    let mut data = Vec::new();
    data.write_string(name)
        .and_then(|()| write_bytes(&mut data, &image))
        .map_err(|error| io::Error::other(error.to_string()))?;
    Ok(Some(data))
}
