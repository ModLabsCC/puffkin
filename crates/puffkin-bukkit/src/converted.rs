//! Chooses whether the jars run converted to Wasm or on Java.

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    time::Instant,
};

use puffkin_jar::{Converter, Plugin, Refusal};
use rayon::prelude::*;
use tracing::{debug, info};

/// How many reasons against a jar the log names.
const SHOWN_REASONS: usize = 3;

/// Either all jars run converted or none does. One that needs Java starts it anyway, and plugins
/// on both sides would not see each other.
pub enum Converted {
    All {
        converter: Box<Converter>,
        folder: PathBuf,
        /// The plugins that were not loaded yet, by their full path.
        waiting: HashMap<PathBuf, Vec<u8>>,
    },
    None,
}

/// A jar, and why it can't be converted.
struct Unfit {
    jar: PathBuf,
    reason: Refusal,
}

impl Unfit {
    fn new(jar: &Path, reason: Refusal) -> Self {
        Self {
            jar: jar.to_owned(),
            reason,
        }
    }
}

impl std::fmt::Display for Unfit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut reasons: Vec<&str> = self.reason.0.lines().collect();
        let more = reasons.len().saturating_sub(SHOWN_REASONS);
        reasons.truncate(SHOWN_REASONS);
        let name = self.jar.file_name().unwrap_or_default().to_string_lossy();
        write!(f, "{name} cannot be converted: {}", reasons.join(", "))?;
        if more > 0 {
            write!(f, " and {more} more")?;
        }
        Ok(())
    }
}

impl Converted {
    /// Converts all jars next to this one, which has its [`full_path`].
    pub fn folder_of(jar: &Path) -> Self {
        let start = Instant::now();
        match convert_folder_of(jar) {
            Ok((converter, folder, waiting)) => {
                let time = start.elapsed().as_millis();
                info!(
                    "Converted {} Bukkit plugin(s) to Wasm in {time} ms, Java is not needed",
                    waiting.len()
                );
                Self::All {
                    converter: Box::new(converter),
                    folder,
                    waiting,
                }
            }
            Err(unfit) => {
                info!("Bukkit plugins run on Java, {unfit}");
                debug!(
                    "All that keeps the jar from being converted:\n{}",
                    unfit.reason
                );
                Self::None
            }
        }
    }

    /// The jar as a Wasm plugin, or nothing when the jars run on Java.
    pub fn take(&mut self, jar: &Path) -> Result<Option<Vec<u8>>, String> {
        let Self::All {
            converter,
            folder,
            waiting,
        } = self
        else {
            return Ok(None);
        };
        if let Some(wasm) = waiting.remove(jar) {
            return Ok(Some(wasm));
        }
        // Added or changed after the start. The others run already, so it has to fit to them
        convert_later(converter, folder, jar)
            .map(Some)
            .map_err(|unfit| format!("the server has to restart, {unfit}"))
    }
}

type Folder = (Converter, PathBuf, HashMap<PathBuf, Vec<u8>>);

fn convert_folder_of(jar: &Path) -> Result<Folder, Unfit> {
    let unread = |e: std::io::Error| Unfit::new(jar, Refusal::new(e.to_string()));
    let folder = jar.parent().unwrap_or(jar).to_owned();
    let plugins = read_all(jars_in(&folder).map_err(unread)?)?;
    let converter = Converter::new().map_err(|reason| Unfit::new(jar, reason))?;
    let waiting = plugins
        .into_par_iter()
        .map(|(jar, plugin)| match converter.convert(&plugin) {
            Ok(wasm) => Ok((jar, wasm)),
            Err(reason) => Err(Unfit::new(&jar, reason)),
        })
        .collect::<Result<_, _>>()?;
    Ok((converter, folder, waiting))
}

fn convert_later(converter: &Converter, folder: &Path, jar: &Path) -> Result<Vec<u8>, Unfit> {
    let unfit = |reason| Unfit::new(jar, reason);
    let mut jars = jars_in(folder).map_err(|e| unfit(Refusal::new(e.to_string())))?;
    jars.retain(|other| other != jar);
    jars.insert(0, jar.to_owned());
    let plugins = read_all(jars)?;
    converter.convert(&plugins[0].1).map_err(unfit)
}

/// The same for each way to write the path of a file that exists. A link to a jar elsewhere stays
/// in its folder.
pub fn full_path(jar: &Path) -> std::io::Result<PathBuf> {
    fs::metadata(jar)?;
    let path = std::path::absolute(jar)?;
    let folder = fs::canonicalize(path.parent().unwrap_or(&path))?;
    Ok(folder.join(path.file_name().unwrap_or_default()))
}

fn jars_in(folder: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut jars = Vec::new();
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        if crate::is_jar(&path) && path.is_file() {
            jars.push(path);
        }
    }
    Ok(jars)
}

/// Opens the jars, which must not know about each other.
fn read_all(jars: Vec<PathBuf>) -> Result<Vec<(PathBuf, Plugin)>, Unfit> {
    let mut plugins = Vec::new();
    for jar in jars {
        let plugin = fs::read(&jar)
            .map_err(|e| Refusal::new(e.to_string()))
            .and_then(|bytes| Plugin::read(&bytes));
        match plugin {
            Ok(plugin) => plugins.push((jar, plugin)),
            Err(reason) => return Err(Unfit::new(&jar, reason)),
        }
    }
    for (index, (jar, plugin)) in plugins.iter().enumerate() {
        let mut others = plugins
            .iter()
            .enumerate()
            .filter(|(other, _)| *other != index);
        if others.any(|(_, (_, other))| plugin.knows(other)) {
            return Err(Unfit::new(jar, Refusal::new("another plugin it uses")));
        }
    }
    Ok(plugins)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::full_path;

    #[test]
    fn a_path_has_one_form() -> std::io::Result<()> {
        let path = full_path(Path::new("src/converted.rs"))?;
        assert!(path.is_absolute());
        for other in ["./src/converted.rs", "src/../src/converted.rs"] {
            assert_eq!(full_path(Path::new(other))?, path);
        }
        assert_eq!(
            full_path(Path::new("Cargo.toml"))?.parent(),
            path.ancestors().nth(2)
        );
        assert!(full_path(Path::new("src/missing.jar")).is_err());
        Ok(())
    }
}
