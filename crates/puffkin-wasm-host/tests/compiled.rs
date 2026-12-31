//! Loads `placeholder_fixture` of `puffkin-plugin-api` without compiling it.
//!
//! The fixture is compiled for `wasm32-wasip3`, so the first run needs
//! `rustup target add wasm32-wasip3`

// The Android emulator job has no cargo to build the fixture with
#![cfg(not(target_os = "android"))]

mod fixture;

use std::{error::Error, fs, io, path::Path, sync::Arc};

use puffkin_core::content::Content;
use puffkin_test_support::server_with;
use puffkin_wasm_host::{WasmPluginLoader, compile_plugin};
use tempfile::TempDir;

/// Starts a server with the plugin in a new folder, and stops it. `cache` is in there already.
async fn run_server(
    plugin: &Path,
    shared: Option<&Path>,
    cache: &[(&str, &str)],
) -> Result<TempDir, Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("fixture.wasm");
    fs::copy(plugin, &path)?;
    for (name, content) in cache {
        let file = folder.path().join("cache").join(name);
        fs::create_dir_all(file.parent().ok_or("no folder")?)?;
        fs::write(file, content)?;
    }

    let server = server_with(&folder, Content::EMPTY, |_| ()).await?;
    let mut loader = WasmPluginLoader::new(fixture::LINKS);
    if let Some(shared) = shared {
        loader = loader.with_shared_cache(shared.to_owned());
    }
    let loader = Arc::new(loader);
    let manager = &server.plugin_manager;
    manager.add_loader(&server, loader.clone()).await;
    manager.try_load_plugin(&server, &path).await?;
    loader.remove_unused_compiled();
    server.stop();
    server.shutdown().await;
    Ok(folder)
}

fn files_in(folder: &Path) -> io::Result<Vec<String>> {
    let names = fs::read_dir(folder)?
        .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
        .collect::<io::Result<_>>();
    match names {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        names => names,
    }
}

/// A server keeps everything that it compiles in its own cache.
#[tokio::test(flavor = "multi_thread")]
async fn servers_share_compiled_plugins() -> Result<(), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    let plugin = folder.path().join("fixture.wasm");
    fixture::build("placeholder_fixture", &plugin)?;
    let shared = tempfile::tempdir()?;
    compile_plugin(&plugin, shared.path()).await?;
    let compiled = files_in(shared.path())?;
    let [name] = compiled.as_slice() else {
        return Err(format!("not one compiled plugin: {compiled:?}").into());
    };

    for _ in 0..2 {
        let server = run_server(&plugin, Some(shared.path()), &[]).await?;
        assert!(!server.path().join("cache").exists());
    }

    let broken = shared.path().join(name);
    // The servers from before still have the old file mapped, and Linux ends whoever reads behind the end of a cut one.
    fs::remove_file(&broken)?;
    fs::write(&broken, "broken")?;
    let server = run_server(&plugin, Some(shared.path()), &[]).await?;
    assert_eq!(files_in(&server.path().join("cache"))?, compiled);
    assert_eq!(fs::read_to_string(broken)?, "broken");
    assert_eq!(files_in(shared.path())?, compiled);
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn old_compiled_plugins_go_away() -> Result<(), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    let plugin = folder.path().join("fixture.wasm");
    fixture::build("placeholder_fixture", &plugin)?;
    let old = [
        ("0a1b-0.4.2.cwasm", ""),
        (".0a1b-0.4.2.cwasm.7.0.tmp", ""),
        ("modules/wasmtime-51.0.2/0a1b", ""),
        ("worldgen/modules/wasmtime-51.0.2/0a1b", ""),
    ];
    let server = run_server(&plugin, None, &old).await?;
    let mut left = files_in(&server.path().join("cache"))?;
    left.sort();
    let [compiled, worldgen] = left.as_slice() else {
        return Err(format!("wrong files left: {left:?}").into());
    };
    assert!(!compiled.starts_with('.') && !compiled.starts_with("0a1b"));
    assert_eq!(worldgen, "worldgen");
    Ok(())
}
