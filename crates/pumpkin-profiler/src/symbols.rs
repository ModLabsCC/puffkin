//! Turns code addresses into function names.

use std::ptr::without_provenance_mut;

use rustc_hash::FxHashMap;

/// System libraries only name their public functions. A longer distance than this from such a
/// name means the address belongs to a nameless function behind it.
const MAX_EXPORT_SIZE: usize = 0x400;

/// A function at an address. Inlined calls give several for one address.
#[derive(Clone, Debug)]
pub struct Function {
    pub name: String,
    pub location: Option<String>,
}

#[derive(Default)]
pub struct Symbols {
    functions: FxHashMap<u64, Vec<Function>>,
    resolved: usize,
}

impl Symbols {
    /// The functions at `address`, innermost first. Never empty.
    pub fn resolve(&mut self, address: u64) -> &[Function] {
        self.functions.entry(address).or_insert_with(|| {
            let mut functions = Vec::new();
            // The resolver expects return addresses and subtracts one.
            backtrace::resolve(without_provenance_mut(address as usize + 1), |symbol| {
                if let Some(name) = symbol.name() {
                    // The alternate form leaves out the hash.
                    let name = format!("{name:#}");
                    let name = readable_part(&name).unwrap_or(name);
                    let is_far = cfg!(windows)
                        && symbol.filename().is_none()
                        && !name.contains("::")
                        && symbol.addr().is_some_and(|start| {
                            (address as usize).saturating_sub(start.addr()) > MAX_EXPORT_SIZE
                        });
                    functions.push(Function {
                        name: if is_far {
                            format!("system code after {name}")
                        } else {
                            name
                        },
                        location: symbol.filename().map(|file| {
                            let file = shorten(&file.to_string_lossy());
                            symbol
                                .lineno()
                                .map_or_else(|| file.clone(), |line| format!("{file}:{line}"))
                        }),
                    });
                }
            });
            if functions.is_empty() {
                functions.push(Function {
                    name: format!("{address:#x}"),
                    location: None,
                });
            } else {
                self.resolved += 1;
            }
            functions
        })
    }

    /// Share of the addresses that have a name.
    pub fn coverage(&self) -> f64 {
        if self.functions.is_empty() {
            return 1.0;
        }
        self.resolved as f64 / self.functions.len() as f64
    }
}

/// The identifiers in a mangled name that Windows cut off, which cannot be demangled any more.
/// Symbol files without debug information hold at most 255 characters of a name.
fn readable_part(name: &str) -> Option<String> {
    let mut rest = name.strip_prefix('R')?;
    if name.contains("::") || !rest.starts_with(|first: char| first.is_ascii_uppercase()) {
        return None;
    }
    let mut path = String::new();
    while let Some(tag) = rest.chars().next() {
        if tag.is_ascii_digit() {
            let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
            let length: usize = rest[..digits].parse().ok()?;
            let identifier = rest[digits..].strip_prefix('_').unwrap_or(&rest[digits..]);
            let Some(text) = identifier.get(..length) else {
                break;
            };
            path.push_str(text);
            path.push_str("::");
            rest = &identifier[length..];
        } else if matches!(tag, 's' | 'B') {
            // A disambiguator or a reference to an earlier part, both of which end in `_`.
            rest = rest.split_once('_')?.1;
        } else {
            rest = rest.get(1..)?;
        }
    }
    (!path.is_empty()).then(|| path + "...")
}

/// Cuts a source path down to its crate, so reports do not contain the builder's home folder.
fn shorten(path: &str) -> String {
    let path = path.replace('\\', "/");
    ["/crates/", "/tools/", "/registry/src/", "/library/"]
        .into_iter()
        .find_map(|marker| {
            let start = path.rfind(marker)?;
            let rest = &path[start + 1..];
            // The registry folder name has a hash in it.
            let rest = rest
                .strip_prefix("registry/src/")
                .and_then(|rest| rest.split_once('/'))
                .map_or(rest, |(_, rest)| rest);
            Some(rest.to_owned())
        })
        .or_else(|| path.rsplit('/').next().map(str::to_owned))
        .unwrap_or(path)
}

#[cfg(test)]
mod tests {
    use super::{readable_part, shorten};

    #[test]
    fn a_cut_off_name_stays_readable() {
        // As reported by Windows for a function whose full name is longer.
        let name = "RINvXsf_NtCsgnJKlIo1UCU_5alloc3vecINtB6_3VecyEINtNtNtNtCs5tl1yFn7Ubu_4core\
                    4iter6traits7collect12FromIteratoryE9from_iterINtNtNtBP_8adapters6fil";
        assert_eq!(
            readable_part(name).as_deref(),
            Some(
                "alloc::vec::Vec::core::iter::traits::collect::FromIterator::from_iter::adapters::..."
            )
        );
        assert_eq!(readable_part("RtlFreeHeap"), None);
        assert_eq!(readable_part("ReadFile"), None);
        assert_eq!(readable_part("pumpkin_core::Ready"), None);
    }

    #[test]
    fn source_paths_do_not_reveal_the_build_machine() {
        assert_eq!(
            shorten(r"C:\Users\someone\src\blazekin\crates\pumpkin-core\src\lib.rs"),
            "crates/pumpkin-core/src/lib.rs"
        );
        assert_eq!(
            shorten(
                "/home/someone/.cargo/registry/src/index.crates.io-1949/rayon-1.12.0/src/lib.rs"
            ),
            "rayon-1.12.0/src/lib.rs"
        );
        assert_eq!(shorten("/home/someone/other/main.rs"), "main.rs");
    }
}
