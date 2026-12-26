//! Blueprints that players share through the server. They are files that the server owner can
//! add and remove at any time.

use std::{
    fs::{self, File},
    io::{self, BufReader},
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool, atomic::Ordering},
};

use puffkin_core::{entity::player::Player, server::Server};
use puffkin_protocol::{
    java::client::play::CCustomPayload,
    ser::{NetworkReadExt, NetworkWriteExt, ReadingError, WritingError},
};
use tracing::warn;

use crate::{
    Axiom,
    blueprint::{Blueprint, FileResult, Header, Layout},
    context::{Context, warn_player},
    permission::Permission,
    player::MAX_NAME_LENGTH,
    wire::{ClientBlocks, MAX_PAYLOAD_SIZE},
};

const FOLDER: &str = "axiom/blueprints";
const EXTENSION: &str = "bp";
/// Links to folders above would never end otherwise.
const MAX_FOLDER_DEPTH: usize = 16;

/// Whether players have to get the list again.
#[derive(Default)]
pub struct Changed(Arc<AtomicBool>);

/// Sends the list to everyone again after an upload.
pub fn tick(axiom: &Axiom, server: &Arc<Server>) {
    if !axiom.blueprints_changed.0.swap(false, Ordering::Relaxed) {
        return;
    }
    let players = server
        .get_all_players()
        .into_iter()
        .filter_map(|player| Some((layout_of(axiom.context(server, &player))?, player)))
        .collect();
    send_list(server, players);
}

pub fn send_list_to(context: Context) {
    if let Some(layout) = layout_of(context) {
        send_list(context.server, vec![(layout, context.player.clone())]);
    }
}

/// How the player gets the list. `None` if they may not see it.
fn layout_of(context: Context) -> Option<Layout> {
    let blocks = context.blocks()?;
    (context.axiom.config.blueprint_sharing && context.may(Permission::BlueprintManifest))
        .then_some(blocks.client().blueprints)
}

fn send_list(server: &Server, players: Vec<(Layout, Arc<Player>)>) {
    if players.is_empty() {
        return;
    }
    server.runtime.spawn_blocking(move || {
        let mut blueprints = Vec::new();
        find_blueprints(Path::new(FOLDER), "/", 0, &mut blueprints);
        for layout in Layout::EVERY {
            let mut players = players
                .iter()
                .filter(|(wanted, _)| *wanted == layout)
                .map(|(_, player)| player)
                .peekable();
            if players.peek().is_none() {
                continue;
            }
            let parts = manifest(&blueprints, layout);
            for player in players {
                for part in &parts {
                    let packet = CCustomPayload::new("axiom:blueprint_manifest", part);
                    player.try_send_client_packet(&packet);
                }
            }
        }
    });
}

/// `ServerBlueprintManager.loadRegistryFromFolder`, which only needs the start of every file.
fn find_blueprints(folder: &Path, name: &str, depth: usize, found: &mut Vec<(String, Header)>) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for path in entries.filter_map(|entry| Some(entry.ok()?.path())) {
        if path.is_dir() {
            if depth < MAX_FOLDER_DEPTH
                && let Some(folder) = path.file_name().and_then(|folder| folder.to_str())
            {
                find_blueprints(&path, &format!("{name}{folder}/"), depth + 1, found);
            }
            continue;
        }
        if path
            .extension()
            .is_none_or(|extension| extension != EXTENSION)
        {
            continue;
        }
        let header = File::open(&path)
            .map_err(Into::into)
            .and_then(|file| Header::read_file(&mut BufReader::new(file)));
        match (header, path.file_stem().and_then(|stem| stem.to_str())) {
            (Ok((header, _)), Some(stem)) => found.push((format!("{name}{stem}"), header)),
            (Ok(_), None) => {}
            (Err(error), _) => warn!("Failed to read blueprint {}: {error}", path.display()),
        }
    }
}

/// `ServerBlueprintManager.sendManifest`: packets that are not too large.
fn manifest(blueprints: &[(String, Header)], layout: Layout) -> Vec<Vec<u8>> {
    // The first one replaces the list of the client.
    let mut parts = vec![vec![1]];
    for (name, header) in blueprints {
        let mut entry = Vec::new();
        let written = entry
            .write_string(name)
            .and_then(|()| header.write(&mut entry, layout));
        if written.is_err() || entry.len() >= MAX_PAYLOAD_SIZE {
            warn!("Blueprint {name} is too large for the list");
            continue;
        }
        if let Some(part) = parts.last_mut()
            && part.len() + entry.len() <= MAX_PAYLOAD_SIZE
        {
            part.append(&mut entry);
        } else {
            entry.insert(0, 0);
            parts.push(entry);
        }
    }
    for part in &mut parts {
        part.push(0); // An empty name ends the list
    }
    parts
}

/// The file for a name like `/folder/name`. `None` if it could be outside of the folder.
fn path_of(name: &str) -> Option<PathBuf> {
    let name = name.replace('\\', "/");
    let mut path = PathBuf::from(FOLDER);
    for part in name.strip_prefix('/')?.split('/') {
        let is_valid = !part.is_empty()
            // Also the current and the parent folder, and on Windows the same with other dots.
            && !part.ends_with(['.', ' '])
            && !part.contains(|c: char| c.is_control() || "<>:\"|?*".contains(c));
        if !is_valid {
            return None;
        }
        path.push(part);
    }
    path.as_mut_os_string().push(".");
    path.as_mut_os_string().push(EXTENSION);
    Some(path)
}

/// `BlueprintRequestPacketListener`.
pub fn request(context: Context, reader: &mut &[u8]) -> Result<(), ReadingError> {
    let name = reader.get_str_bounded(MAX_NAME_LENGTH)?.into_string();
    if !context.may(Permission::BlueprintRequest) {
        return Ok(());
    }
    let (Some(blocks), Some(path)) = (context.blocks(), path_of(&name)) else {
        return Ok(());
    };
    let player = context.player.clone();
    context
        .server
        .runtime
        .spawn_blocking(move || match response(&name, &path, &blocks) {
            Ok(data) => player
                .try_send_client_packet(&CCustomPayload::new("axiom:response_blueprint", &data)),
            Err(error) => warn!("Failed to read blueprint {}: {error}", path.display()),
        });
    Ok(())
}

fn response(name: &str, path: &Path, blocks: &ClientBlocks) -> FileResult<Vec<u8>> {
    let blueprint = Blueprint::read_file(&mut BufReader::new(File::open(path)?))?;
    let mut data = Vec::new();
    data.write_string(name)
        .and_then(|()| blueprint.write(&mut data, blocks))
        .map_err(|error: WritingError| error.to_string())?;
    Ok(data)
}

/// `UploadBlueprintPacketListener`.
pub fn upload(context: Context, reader: &mut &[u8]) -> Result<(), ReadingError> {
    let name = reader.get_str_bounded(MAX_NAME_LENGTH)?.into_string();
    let Some(blocks) = context.blocks() else {
        return Ok(());
    };
    if !context.may(Permission::BlueprintUpload) {
        *reader = &[];
        return Ok(());
    }
    // Blocks that can't be placed can still be shared.
    let blocks = blocks.with_every_block();
    let blueprint = Blueprint::read(reader, &blocks)?;
    let Some(path) = name
        .strip_suffix(EXTENSION)
        .and_then(|name| name.strip_suffix('.'))
        .and_then(path_of)
    else {
        return Ok(());
    };
    let player = context.player.clone();
    let changed = context.axiom.blueprints_changed.0.clone();
    context.server.runtime.spawn_blocking(move || {
        match blueprint
            .write_file(blocks.client())
            .and_then(|file| Ok(write_file(&path, &file)?))
        {
            Ok(()) => changed.store(true, Ordering::Relaxed),
            Err(error) => {
                warn!("Failed to save blueprint {}: {error}", path.display());
                warn_player(&player, "Axiom: Failed to save the blueprint".to_string());
            }
        }
    });
    Ok(())
}

/// Never leaves half a file behind.
fn write_file(path: &Path, content: &[u8]) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let unfinished = path.with_extension("bp.tmp");
    fs::write(&unfinished, content)?;
    fs::rename(unfinished, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_never_leave_the_folder() {
        for (name, path) in [
            ("/house", "axiom/blueprints/house.bp"),
            ("/a/b.c/house 1", "axiom/blueprints/a/b.c/house 1.bp"),
            ("\\a\\house", "axiom/blueprints/a/house.bp"),
        ] {
            assert_eq!(path_of(name), Some(PathBuf::from(path)), "{name}");
        }
        for name in [
            "",
            "/",
            "house",
            "/..",
            "/../house",
            "/a/../../house",
            "/a/.. /house",
            "/\\..\\house",
            "//server/house",
            "/C:/house",
            "/house:stream",
            "/house\0",
        ] {
            assert_eq!(path_of(name), None, "{name:?}");
        }
    }
}
