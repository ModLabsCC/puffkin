use std::sync::Arc;

use crate::{content::Content, server::Server, world::World};
use puffkin_data::dimension::Dimension;
use puffkin_world::world_info::WorldInfoError;

#[path = "../../puffkin-test-support/src/lib.rs"]
mod shared;
pub use shared::*;

const CONTENT: Content = Content::EMPTY;

pub async fn server(folder: &tempfile::TempDir) -> Result<Arc<Server>, WorldInfoError> {
    shared::server(folder, CONTENT).await
}

pub fn world(folder: &tempfile::TempDir) -> Arc<World> {
    shared::world(folder, CONTENT)
}

pub fn world_in_dimension(folder: &tempfile::TempDir, dimension: Dimension) -> Arc<World> {
    shared::world_in_dimension(folder, dimension, CONTENT)
}
