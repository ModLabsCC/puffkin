//! Compiled plugins, so that only the first start with a plugin has to compile it.
//!
//! They are machine code that runs outside of the plugin sandbox, so nobody but Puffkin and
//! whoever runs the server may write to a folder with them.
//!
//! Servers map the files into their memory. Changing one in place can crash them, so a new file has to replace it.

use std::{
    collections::{HashMap, HashSet},
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    io,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
};

use puffkin_core::{
    build_info::version,
    plugin::cache::{calculate_hash_for_bytes, write_atomically},
};
use wasmtime::{Engine, component::Component};

use crate::{
    plugin::PluginInitError,
    runtime::{engine_config, inspect_plugin},
};

const EXTENSION: &str = ".cwasm";

/// Where Puffkin 0.4 let Wasmtime keep a second copy of each plugin.
const SECOND_COPIES: &str = "modules";

#[derive(Default)]
pub struct CompiledPlugins {
    /// Whoever runs the servers fills this folder. It is only read here.
    shared: Option<PathBuf>,
    /// The caches of this server, each with the files that its plugins use.
    used: Mutex<HashMap<PathBuf, HashSet<String>>>,
}

impl CompiledPlugins {
    pub fn with_shared(folder: PathBuf) -> Self {
        Self {
            shared: Some(folder),
            ..Self::default()
        }
    }

    fn used(&self) -> MutexGuard<'_, HashMap<PathBuf, HashSet<String>>> {
        self.used.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub async fn load(
        &self,
        engine: &Engine,
        wasm: &[u8],
        cache: &Path,
    ) -> Result<Component, PluginInitError> {
        let name = file_name(engine, wasm);
        self.used().entry(cache.to_owned()).or_default();
        if let Some(shared) = &self.shared {
            let path = shared.join(&name);
            match read(engine, &path) {
                Ok(Some(component)) => return Ok(component),
                Ok(None) => {}
                Err(error) => tracing::warn!(
                    "Compiling a plugin, because {} does not load: {}",
                    path.display(),
                    error.root_cause()
                ),
            }
        }

        let path = cache.join(&name);
        self.used()
            .entry(cache.to_owned())
            .or_default()
            .insert(name);
        if let Ok(Some(component)) = read(engine, &path) {
            return Ok(component);
        }
        let component =
            Component::new(engine, wasm).map_err(PluginInitError::ComponentNewFailed)?;
        let compiled = component
            .serialize()
            .map_err(PluginInitError::ComponentCacheSerializeFailed)?;
        write_atomically(&path, &compiled)
            .await
            .map_err(PluginInitError::ComponentCacheWriteFailed)?;
        Ok(component)
    }

    pub fn remove_unused(&self) {
        for (cache, used) in &*self.used() {
            if let Err(error) = remove_unused(cache, used) {
                tracing::warn!("Failed to clean up {}: {error}", cache.display());
            }
        }
    }
}

fn remove_unused(cache: &Path, used: &HashSet<String>) -> io::Result<()> {
    let entries = match fs::read_dir(cache) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        entries => entries?,
    };
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name == SECOND_COPIES {
            fs::remove_dir_all(entry.path())?;
        // Half-written ones have more behind the extension.
        } else if name.contains(EXTENSION) && !used.contains(&*name) {
            fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

/// Names the plugin, the version of Puffkin, and what the machine code needs: the processor with
/// its features, and the version and settings of Wasmtime.
fn file_name(engine: &Engine, wasm: &[u8]) -> String {
    let mut needs = DefaultHasher::new();
    engine.precompile_compatibility_hash().hash(&mut needs);
    let plugin = calculate_hash_for_bytes(wasm);
    format!("{plugin}-{}-{:016x}{EXTENSION}", version(), needs.finish())
}

fn read(engine: &Engine, path: &Path) -> wasmtime::Result<Option<Component>> {
    if !path.exists() {
        return Ok(None);
    }
    // SAFETY: Wasmtime made the file from the plugin in its name. Nobody else may write to the
    // folder, see the top of this file.
    unsafe { Component::deserialize_file(engine, path) }.map(Some)
}

/// Compiles the plugin at `path` into a folder that servers share.
///
/// Does nothing if the folder has it already.
///
/// # Errors
/// Returns an error if the file is not a plugin for this version, or cannot be compiled or stored.
pub async fn compile_plugin(path: &Path, shared: &Path) -> Result<(), PluginInitError> {
    let wasm = tokio::fs::read(path)
        .await
        .map_err(PluginInitError::FileReadFailed)?;
    inspect_plugin(&wasm)?;
    let engine = Engine::new(&engine_config()).map_err(PluginInitError::EngineCreationFailed)?;
    let path = shared.join(file_name(&engine, &wasm));
    if matches!(read(&engine, &path), Ok(Some(_))) {
        return Ok(());
    }
    let compiled = engine
        .precompile_component(&wasm)
        .map_err(PluginInitError::ComponentNewFailed)?;
    write_atomically(&path, &compiled)
        .await
        .map_err(PluginInitError::ComponentCacheWriteFailed)
}
