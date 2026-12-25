use std::sync::Arc;

use puffkin_core::{content::Content, server::Server, world::World};
pub use puffkin_test_support::*;
use puffkin_world::world_info::WorldInfoError;

const CONTENT: Content = Content {
    blocks: crate::registry::default_registry,
    items: puffkin_items::default_registry,
    mobs: puffkin_mobs::constructor,
    ..Content::EMPTY
};

pub async fn server(folder: &tempfile::TempDir) -> Result<Arc<Server>, WorldInfoError> {
    puffkin_test_support::server(folder, CONTENT).await
}

pub fn world(folder: &tempfile::TempDir) -> Arc<World> {
    puffkin_test_support::world(folder, CONTENT)
}
