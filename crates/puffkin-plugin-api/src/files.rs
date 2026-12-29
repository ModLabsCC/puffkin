//! Files in the folder of the plugin
//!
//! They need the permission [`FS_WRITE_DATA`](crate::permissions::FS_WRITE_DATA). For what owners
//! change by hand, see [`settings`](crate::settings).
//!
//! ```rust,ignore
//! #[derive(Default, Serialize, Deserialize)]
//! struct Homes {
//!     by_player: BTreeMap<String, [i32; 3]>,
//! }
//!
//! let mut homes: Homes = files::load_json("homes.json")?;
//! homes.by_player.insert(player.get_id().to_string(), [0, 64, 0]);
//! files::save_json("homes.json", &homes)?;
//! ```
//!
//! The derives come from the crate `serde`

use std::{
    fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
    sync::OnceLock,
};

use serde::{Serialize, de::DeserializeOwned};

use crate::Result;

static FOLDER: OnceLock<PathBuf> = OnceLock::new();

pub(crate) fn set_folder(folder: String) {
    FOLDER.get_or_init(|| folder.into());
}

/// Reads data that [`save_json`] wrote. Without a file, it is the default
///
/// # Errors
///
/// If the file cannot be read. The message says in which line the mistake is. Do not go on with
/// the default then, because the next save would replace what is in the file
pub fn load_json<T: DeserializeOwned + Default>(name: &str) -> Result<T> {
    read(name)?.map_or_else(
        || Ok(T::default()),
        |text| serde_json::from_str(&text).map_err(|error| format!("{name}: {error}")),
    )
}

/// Writes data as JSON, see [`write()`]
///
/// # Errors
///
/// If the data does not fit into JSON or the file cannot be written
pub fn save_json(name: &str, data: &impl Serialize) -> Result<()> {
    let text = serde_json::to_string_pretty(data).map_err(|error| format!("{name}: {error}"))?;
    write(name, text + "\n")
}

/// Writes a file in one step, so that a crash leaves either the old or the new one
///
/// Creates the folders in the name, such as in `homes/spawn.json`
///
/// # Errors
///
/// If the file cannot be written. The old one is still there then
pub fn write(name: &str, contents: impl AsRef<[u8]>) -> Result<()> {
    let path = path(name)?;
    replace(&path, contents.as_ref()).map_err(|error| {
        format!("Cannot write {name}, which takes the permission fs.write.data: {error}")
    })
}

/// `None` if there is no such file
pub(crate) fn read(name: &str) -> Result<Option<String>> {
    match fs::read_to_string(path(name)?) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("Cannot read {name}: {error}")),
    }
}

/// The names of the files in a folder, which is empty if it does not exist
pub(crate) fn names(folder: &str) -> Result<Vec<String>> {
    let entries = match fs::read_dir(path(folder)?) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("Cannot read {folder}: {error}")),
    };
    let names = entries.filter_map(|entry| entry.ok()?.file_name().into_string().ok());
    Ok(names.collect())
}

/// The line of a position in a text, starting at 1
pub(crate) fn line(text: &str, position: usize) -> usize {
    let before = text.as_bytes().iter().take(position);
    before.filter(|byte| **byte == b'\n').count() + 1
}

fn path(name: &str) -> Result<PathBuf> {
    let folder = FOLDER.get().ok_or("Files take until on_load")?;
    Ok(folder.join(name))
}

fn replace(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let mut new = path.as_os_str().to_owned();
    new.push(".new");
    let mut file = fs::File::create(&new)?;
    file.write_all(contents)?;
    // Otherwise the name can point to the new file before its contents are on the disk
    file.sync_all()?;
    fs::rename(new, path)
}

/// All tests of one process share it, so each only touches its own files
#[cfg(test)]
pub(crate) fn use_test_folder() -> &'static Path {
    let folder = std::env::temp_dir().join(format!("puffkin-files-{}", std::process::id()));
    FOLDER.get_or_init(|| folder)
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeMap, fs};

    use super::{load_json, save_json, use_test_folder};
    use crate::{Result, Settings};

    #[derive(Settings)]
    struct Shop {
        #[default(100)]
        start_coins: u32,
    }

    #[test]
    fn a_broken_file_stays_as_it_is() -> Result<()> {
        let folder = use_test_folder();
        let mut homes: BTreeMap<String, [i32; 3]> = load_json("homes/all.json")?;
        homes.insert("Steve".into(), [0, 64, 0]);
        save_json("homes/all.json", &homes)?;
        assert_eq!(load_json("homes/all.json"), Ok(homes));
        // Nothing but the file itself
        let files = fs::read_dir(folder.join("homes")).map_err(|error| error.to_string())?;
        assert_eq!(files.count(), 1);

        assert_eq!(Shop::load()?.start_coins, 100);
        for (file, broken) in [("homes/all.json", "{\n  1"), ("settings.toml", "\n= 5")] {
            fs::write(folder.join(file), broken).map_err(|error| error.to_string())?;
        }
        let error = load_json::<BTreeMap<String, u32>>("homes/all.json").err();
        assert!(error.is_some_and(|error| error.contains("line 2")));
        assert!(Shop::load().is_err_and(|error| error.starts_with("settings.toml, line 2: ")));
        assert!(Shop::default().save().is_err());
        let settings = fs::read_to_string(folder.join("settings.toml"));
        assert_eq!(settings.ok().as_deref(), Some("\n= 5"));

        fs::remove_dir_all(folder.join("homes")).map_err(|error| error.to_string())?;
        fs::remove_file(folder.join("settings.toml")).map_err(|error| error.to_string())
    }
}
