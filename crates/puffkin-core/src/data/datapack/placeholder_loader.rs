use std::collections::HashMap;
use std::path::Path;

use puffkin_util::text::TextComponent;
use tracing::warn;

use super::dynamic_registry_loader::load_registry_dir_recursive;

/// Loads the texts of `placeholder/<name>.json` for `%<namespace>_<name>%`.
pub(super) fn load_placeholders_from_dir(
    namespace: &str,
    dir: &Path,
    placeholders: &mut HashMap<String, TextComponent>,
) -> usize {
    let mut loaded = 0;
    load_registry_dir_recursive(
        namespace,
        dir,
        dir,
        &mut |id, json| match serde_json::from_value(json) {
            Ok(text) => {
                placeholders.insert(id.replacen(':', "_", 1), text);
                loaded += 1;
            }
            Err(error) => warn!("Placeholder {id} is not a text component: {error}"),
        },
    );
    loaded
}
