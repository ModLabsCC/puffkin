use std::{path::PathBuf, sync::Arc};

use puffkin_config::world::LevelConfig;
use puffkin_data::dimension::Dimension;

use crate::level::Level;

pub fn into_level(
    dimension: Dimension,
    level_config: &LevelConfig,
    base_directory: PathBuf,
    seed: i64,
) -> std::io::Result<Arc<Level>> {
    Level::from_root_folder(level_config, base_directory, seed, dimension)
}
