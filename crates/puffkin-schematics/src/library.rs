//! The folder with the files.

use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
};

use crate::schematic::{self, FileError, Schematic};

/// Next to `puffkin.toml`.
const FOLDER: &str = "schematics";
const EXTENSIONS: [&str; 3] = ["litematic", "schem", "schematic"];
/// How deep folders may be nested.
const MAX_DEPTH: u32 = 8;

pub struct SchematicFile {
    /// The path in the folder without the extension.
    pub name: String,
    path: PathBuf,
}

/// All files in the folder and the folders in it, sorted by name.
pub fn files() -> Vec<SchematicFile> {
    let mut files = Vec::new();
    // Without the folder there are no files.
    let _ = find(Path::new(FOLDER), "", 0, &mut files);
    files.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.path.cmp(&b.path)));
    files
}

fn find(folder: &Path, prefix: &str, depth: u32, files: &mut Vec<SchematicFile>) -> io::Result<()> {
    for entry in fs::read_dir(folder)?.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if depth < MAX_DEPTH {
                let prefix = format!("{prefix}{}/", entry.file_name().to_string_lossy());
                find(&path, &prefix, depth + 1, files)?;
            }
            continue;
        }
        let is_supported = path.extension().is_some_and(|extension| {
            EXTENSIONS
                .iter()
                .any(|supported| extension.eq_ignore_ascii_case(supported))
        });
        if is_supported && let Some(name) = path.file_stem() {
            files.push(SchematicFile {
                name: format!("{prefix}{}", name.to_string_lossy()),
                path,
            });
        }
    }
    Ok(())
}

/// Finds a file by its name. Only files in the folder can be found, wherever the name points to.
pub fn find_file(name: &str) -> Option<SchematicFile> {
    files().into_iter().find(|file| {
        file.name == name
            || EXTENSIONS
                .iter()
                .any(|extension| name.strip_suffix(extension) == Some(&format!("{}.", file.name)))
    })
}

impl SchematicFile {
    pub fn read(&self) -> Result<Schematic, FileError> {
        schematic::read(io::BufReader::new(File::open(&self.path)?))
    }
}
