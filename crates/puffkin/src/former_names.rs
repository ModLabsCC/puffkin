//! Moves servers from before the renaming to Puffkin over to the current names at their start.
//!
//! Temporary: remove this file, its calls in `dedicated_server` and the `flate2` dependency once
//! our test servers have started with it.

use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::exit,
};

use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use puffkin_config::{
    PuffkinConfig,
    chunk::{AnvilChunkConfig, ChunkConfig},
};
use puffkin_util::math::vector2::Vector2;
use puffkin_world::chunk::{
    format::{
        anvil::{AnvilRegion, CHUNK_COUNT},
        linear::LinearV2File,
        pump::PumpFile,
    },
    io::{
        RegionFile,
        converter::{ChunkConversionError, RegionFormat, parse_region_file_name},
    },
};
use rayon::prelude::*;
use tracing::{error, info, warn};

/// The server's own names in saved chunks, entities, items and players.
const IN_SAVES: [&[u8]; 9] = [
    b"PumpkinBeaconRefunds",
    b"PumpkinBlockBiomes",
    b"PumpkinCustomData",
    b"PumpkinSummoningCrystal",
    b"PumpkinTerrainStage",
    b"pumpkin:enchantments",
    b"pumpkin:optimization",
    b"pumpkin:sculk_vein_fluid_ticked",
    b"pumpkin:sculk_vein_postprocessing",
];
/// The plugin interface and the permissions of the server's own commands.
const IN_PLUGINS: [&[u8]; 2] = [b"pumpkin:plugin", b"pumpkin:command."];
/// Left in a world that has the current names, so its chunks are read only once.
const WORLD_MARKER: &str = ".puffkin-names";

/// Gives the settings their current name. Without them the server would start with the defaults.
#[expect(
    clippy::print_stderr,
    reason = "the settings are needed before logging is initialized"
)]
pub fn rename_settings(server: &Path) {
    let current = server.join("puffkin.toml");
    for former in ["blazekin.toml", "pumpkin.toml"] {
        let former = server.join(former);
        if current.exists() || !former.exists() {
            continue;
        }
        if let Err(error) = fs::rename(&former, &current) {
            eprintln!(
                "Cannot rename {} to puffkin.toml: {error}",
                former.display()
            );
            exit(1);
        }
    }
}

/// Replaces the former names in the plugins and the world, or stops the server: it would drop what
/// it doesn't know from the chunks it saves.
pub async fn update(server: PathBuf, config: &PuffkinConfig) {
    let world = server.join(config.basic.get_world_path());
    let anvil = match &config.advanced.world.chunk {
        ChunkConfig::Anvil(config) => config.clone(),
        _ => AnvilChunkConfig::default(),
    };
    let result = tokio::task::spawn_blocking(move || update_server(&server, &world, &anvil)).await;
    let error = match result {
        Ok(Ok(())) => return,
        Ok(Err(error)) => error.to_string(),
        Err(error) => error.to_string(),
    };
    error!("Cannot move the server to Puffkin's names: {error}");
    exit(1);
}

/// Worlds are read only once, plugins every time because older ones can still be added.
fn update_server(
    server: &Path,
    world: &Path,
    anvil: &AnvilChunkConfig,
) -> Result<(), ChunkConversionError> {
    update_plugins(&server.join("plugins"))?;

    let marker = world.join(WORLD_MARKER);
    if !world.is_dir() || marker.exists() {
        return Ok(());
    }
    let mut saves = Vec::new();
    find_saves(world, &mut saves)?;
    let updated = saves
        .into_par_iter()
        .map(|path| update_save(&path, anvil))
        .sum::<Result<usize, _>>()?;
    fs::write(marker, "")?;
    if updated > 0 {
        info!(
            "Moved {updated} saved chunks and players in {} to Puffkin's names",
            world.display()
        );
    }
    Ok(())
}

/// The current names are just as long, so lengths and offsets in the data stay right.
fn rename(data: &mut [u8], names: &[&[u8]]) -> bool {
    let mut renamed = false;
    for at in 0..data.len() {
        if matches!(data[at], b'P' | b'p') && names.iter().any(|name| data[at..].starts_with(name))
        {
            data[at + 2..at + 4].copy_from_slice(b"ff");
            renamed = true;
        }
    }
    renamed
}

fn update_plugins(plugins: &Path) -> io::Result<()> {
    if !plugins.is_dir() {
        return Ok(());
    }
    let layer = plugins.join("openbukkit");
    let installed = layer.join(".installed-by-blazekin");
    if installed.exists() {
        fs::rename(installed, layer.join(".installed-by-puffkin"))?;
    }
    for entry in fs::read_dir(plugins)? {
        let path = entry?.path();
        // Hosting panels turn plugins off by adding to their name
        let is_wasm = path
            .file_name()
            .is_some_and(|name| name.to_string_lossy().contains(".wasm"));
        if !is_wasm || !path.is_file() {
            continue;
        }
        let mut plugin = fs::read(&path)?;
        if rename(&mut plugin, &IN_PLUGINS) {
            replace(&path, &plugin)?;
            info!("Moved the plugin {} to Puffkin's names", path.display());
        }
    }
    Ok(())
}

/// Finds the region and player files of a world and of the worlds inside its folder.
fn find_saves(folder: &Path, saves: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            find_saves(&path, saves)?;
        } else if folder.ends_with("players/data") || region_of(&path).is_some() {
            saves.push(path);
        }
    }
    Ok(())
}

fn region_of(path: &Path) -> Option<(Vector2<i32>, RegionFormat)> {
    parse_region_file_name(path.file_name()?.to_str()?)
}

fn update_save(path: &Path, anvil: &AnvilChunkConfig) -> Result<usize, ChunkConversionError> {
    match region_of(path) {
        Some((region, RegionFormat::Anvil)) => update_region::<AnvilRegion>(path, region, anvil),
        Some((region, RegionFormat::Linear)) => update_region::<LinearV2File>(path, region, &()),
        Some((region, RegionFormat::Pump)) => update_region::<PumpFile>(path, region, &()),
        None => update_player(path),
    }
}

/// What can't be read stays as it is. The server can't load it either.
fn update_region<R: RegionFile>(
    path: &Path,
    region: Vector2<i32>,
    config: &R::Config,
) -> Result<usize, ChunkConversionError> {
    let mut file = match R::open(path, region) {
        Ok(file) => file,
        Err(error) => {
            warn!("Cannot read {}: {error}", path.display());
            return Ok(0);
        }
    };
    let mut updated = 0;
    for index in 0..CHUNK_COUNT {
        let chunk = file
            .read_chunk(index)
            .and_then(|raw| raw.map(R::decode_chunk).transpose());
        match chunk {
            Ok(Some(chunk)) => {
                let mut chunk = Vec::from(chunk);
                if rename(&mut chunk, &IN_SAVES) {
                    file.stage_chunk(index, R::encode_chunk(chunk.into(), config)?);
                    updated += 1;
                }
            }
            Ok(None) => {}
            Err(error) => warn!("Cannot read chunk {index} of {}: {error}", path.display()),
        }
    }
    if updated > 0 {
        file.flush(true)?;
    }
    Ok(updated)
}

fn update_player(path: &Path) -> Result<usize, ChunkConversionError> {
    let mut player = Vec::new();
    if let Err(error) = GzDecoder::new(fs::File::open(path)?).read_to_end(&mut player) {
        warn!("Cannot read {}: {error}", path.display());
        return Ok(0);
    }
    if !rename(&mut player, &IN_SAVES) {
        return Ok(0);
    }
    let mut packed = GzEncoder::new(Vec::new(), Compression::default());
    packed.write_all(&player)?;
    replace(path, &packed.finish()?)?;
    Ok(1)
}

/// Leaves either the old or the new content at `path`, even after a crash.
fn replace(path: &Path, content: &[u8]) -> io::Result<()> {
    let mut new = path.as_os_str().to_owned();
    new.push(".new");
    fs::write(&new, content)?;
    fs::rename(new, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAVED: &[u8] =
        b"\x0a\0\x11PumpkinCustomData\x08pumpkin:enchantments minecraft:pumpkin Pumpkin";
    const RENAMED: &[u8] =
        b"\x0a\0\x11PuffkinCustomData\x08puffkin:enchantments minecraft:pumpkin Pumpkin";
    const REGION: Vector2<i32> = Vector2::new(-1, 2);

    fn save_region<R: RegionFile>(folder: &Path, config: &R::Config) {
        fs::create_dir_all(folder).unwrap();
        let mut file = R::open(&folder.join(R::file_name(REGION)), REGION).unwrap();
        for (index, chunk) in [(3, SAVED), (1023, b"nothing to rename")] {
            let chunk = R::encode_chunk(chunk.to_vec().into(), config).unwrap();
            file.stage_chunk(index, chunk);
        }
        file.flush(true).unwrap();
    }

    fn read_chunk<R: RegionFile>(folder: &Path, index: usize) -> Vec<u8> {
        let file = R::open(&folder.join(R::file_name(REGION)), REGION).unwrap();
        let raw = file.read_chunk(index).unwrap().unwrap();
        R::decode_chunk(raw).unwrap().into()
    }

    #[test]
    fn former_servers_get_the_current_names() {
        let server = tempfile::tempdir().unwrap();
        let server = server.path();
        fs::write(server.join("pumpkin.toml"), "oldest").unwrap();
        fs::write(server.join("blazekin.toml"), "newest").unwrap();
        rename_settings(server);
        let settings = fs::read_to_string(server.join("puffkin.toml")).unwrap();
        assert_eq!(settings, "newest");

        let world = server.join("world");
        let anvil = AnvilChunkConfig::default();
        let overworld = world.join("dimensions/minecraft/overworld/region");
        let entities = world.join("dimensions/minecraft/overworld/entities");
        // A world of a plugin
        let extra = world.join("lobby/region");
        save_region::<AnvilRegion>(&overworld, &anvil);
        save_region::<LinearV2File>(&entities, &());
        save_region::<PumpFile>(&extra, &());
        let player = world.join("players/data/00000000-0000-0000-0000-000000000000.dat");
        fs::create_dir_all(player.parent().unwrap()).unwrap();
        let mut packed = GzEncoder::new(Vec::new(), Compression::default());
        packed.write_all(SAVED).unwrap();
        fs::write(&player, packed.finish().unwrap()).unwrap();
        let plugin = server.join("plugins/homes.wasm.deactivated");
        fs::create_dir_all(plugin.parent().unwrap()).unwrap();
        fs::write(
            &plugin,
            "pumpkin:plugin/world@0.2.1 pumpkin:command.tps pumpkin",
        )
        .unwrap();

        update_server(server, &world, &anvil).unwrap();
        assert_eq!(read_chunk::<AnvilRegion>(&overworld, 3), RENAMED);
        assert_eq!(read_chunk::<LinearV2File>(&entities, 3), RENAMED);
        assert_eq!(read_chunk::<PumpFile>(&extra, 3), RENAMED);
        assert_eq!(read_chunk::<PumpFile>(&extra, 1023), b"nothing to rename");
        let mut saved = Vec::new();
        GzDecoder::new(fs::File::open(&player).unwrap())
            .read_to_end(&mut saved)
            .unwrap();
        assert_eq!(saved, RENAMED);
        assert_eq!(
            fs::read_to_string(&plugin).unwrap(),
            "puffkin:plugin/world@0.2.1 puffkin:command.tps pumpkin"
        );
    }
}
