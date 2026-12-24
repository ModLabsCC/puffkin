//! Reads what `/plugins` shows about a Bukkit plugin from its jar.

use std::{fs::File, io::Read, path::Path};

/// Paper prefers its own file when a jar has both.
const FILES: [&str; 2] = ["paper-plugin.yml", "plugin.yml"];
/// Largest description file accepted.
const MAX_SIZE: u64 = 1024 * 1024;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Manifest {
    pub name: String,
    pub version: String,
    pub description: String,
    pub authors: Vec<String>,
}

impl Manifest {
    pub fn read(jar: &Path) -> Result<Self, String> {
        let file = File::open(jar).map_err(|e| e.to_string())?;
        let mut archive = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
        let name = FILES
            .into_iter()
            .find(|name| archive.index_for_name(name).is_some())
            .ok_or("the jar has no plugin.yml, it is not a Bukkit plugin")?;
        let mut text = String::new();
        archive
            .by_name(name)
            .map_err(|e| e.to_string())?
            .take(MAX_SIZE)
            .read_to_string(&mut text)
            .map_err(|e| format!("{name}: {e}"))?;
        let manifest = Self::parse(&text);
        if manifest.name.is_empty() {
            return Err(format!("{name} has no name"));
        }
        Ok(manifest)
    }

    /// Reads the top-level keys. The layer parses the whole file itself, so nothing else of YAML
    /// is needed here.
    fn parse(text: &str) -> Self {
        let mut manifest = Self::default();
        let mut in_authors = false;
        for line in text.trim_start_matches('\u{feff}').lines() {
            let item = line.trim_start().strip_prefix("- ");
            if let Some(author) = item.filter(|_| in_authors) {
                manifest.authors.push(scalar(author));
                continue;
            }
            if line.starts_with([' ', '\t', '#']) || line.trim().is_empty() {
                continue;
            }
            in_authors = false;
            let Some((key, value)) = line.split_once(':') else {
                continue;
            };
            match key.trim() {
                "name" => manifest.name = scalar(value),
                "version" => manifest.version = scalar(value),
                "description" => manifest.description = scalar(value),
                "author" => manifest.authors.insert(0, scalar(value)),
                "authors" => {
                    let value = value.trim();
                    in_authors = value.is_empty() || value.starts_with('#');
                    if let Some(list) = value.strip_prefix('[') {
                        let list = list.split(']').next().unwrap_or_default();
                        let authors = list.split(',').map(scalar).filter(|a| !a.is_empty());
                        manifest.authors.extend(authors);
                    }
                }
                _ => {}
            }
        }
        manifest
    }
}

/// A plain or quoted value on one line, without its comment.
fn scalar(value: &str) -> String {
    let value = value.trim();
    for quote in ['"', '\''] {
        if let Some(rest) = value.strip_prefix(quote) {
            return rest.split(quote).next().unwrap_or_default().to_owned();
        }
    }
    let value = value.split(" #").next().unwrap_or_default().trim();
    // A block scalar, whose text is on the following lines
    if matches!(value, "|" | ">" | "|-" | ">-") {
        return String::new();
    }
    value.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_common_forms() {
        let manifest = Manifest::parse(
            "\u{feff}# made by hand\nname: \"Hello\" # quoted\nversion: '1.2'\nauthor: Ann\n\
             authors: [Bob, 'Cy']\ndescription: >-\n  name: not this\ncommands:\n  name:\n    \
             - version: 3\n",
        );
        assert_eq!(
            manifest,
            Manifest {
                name: "Hello".into(),
                version: "1.2".into(),
                description: String::new(),
                authors: vec!["Ann".into(), "Bob".into(), "Cy".into()],
            }
        );
    }

    #[test]
    fn reads_a_list_of_authors() {
        let manifest = Manifest::parse("authors:\n- Ann\n  - 'Bob'\ndepend:\n- Vault\nname: X\n");
        assert_eq!(manifest.authors, ["Ann", "Bob"]);
        assert_eq!(manifest.name, "X");
    }
}
