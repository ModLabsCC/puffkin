//! The version since which clients know a translation key.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::fs;

/// Checked-in list of the translation keys each version added.
const TRANSLATION_VERSIONS: &str = "../../assets/java_multiversion/translation_versions.toml";

/// `core_texts` is the current version's `en_us.json`.
pub fn generate(core_texts: &str) -> String {
    let texts: HashMap<String, String> =
        serde_json::from_str(&fs::read_to_string(core_texts).unwrap()).unwrap();
    let added: BTreeMap<String, Vec<String>> =
        toml::from_str(&fs::read_to_string(TRANSLATION_VERSIONS).unwrap())
            .unwrap_or_else(|error| panic!("{TRANSLATION_VERSIONS}: {error}"));

    let mut versions = BTreeMap::new();
    for (version, keys) in &added {
        for key in keys {
            assert!(
                texts.contains_key(key),
                "{TRANSLATION_VERSIONS}: core has no text {key}"
            );
            assert!(
                versions.insert(key, version).is_none(),
                "{TRANSLATION_VERSIONS}: {key} is listed twice"
            );
        }
    }

    let mut out = String::from(
        "use pumpkin_util::version::JavaMinecraftVersion;

         /// Translation keys and the version that added them, sorted by key. Keys that are not
         /// listed are in every version.
         pub static ADDED_TRANSLATIONS: &[(&str, JavaMinecraftVersion)] = &[",
    );
    for (key, version) in versions {
        let _ = write!(out, "({key:?}, JavaMinecraftVersion::V_{version}),");
    }
    out.push_str("];");
    out
}
