use std::sync::Arc;

use puffkin_core::{content::Content, server::Server, world::World};
use puffkin_data::dimension::Dimension;
pub use puffkin_test_support::*;
use puffkin_world::world_info::WorldInfoError;

const CONTENT: Content = Content {
    mobs: crate::constructor,
    ..Content::EMPTY
};

pub async fn server(folder: &tempfile::TempDir) -> Result<Arc<Server>, WorldInfoError> {
    puffkin_test_support::server(folder, CONTENT).await
}

pub fn world(folder: &tempfile::TempDir) -> Arc<World> {
    puffkin_test_support::world(folder, CONTENT)
}

pub fn world_in_dimension(folder: &tempfile::TempDir, dimension: Dimension) -> Arc<World> {
    puffkin_test_support::world_in_dimension(folder, dimension, CONTENT)
}
