use std::sync::Arc;

use puffkin_core::{content::Content, server::Server};
pub use puffkin_test_support::*;
use puffkin_world::world_info::WorldInfoError;

pub async fn server(folder: &tempfile::TempDir) -> Result<Arc<Server>, WorldInfoError> {
    let content = Content {
        commands: crate::default_dispatcher,
        ..Content::EMPTY
    };
    puffkin_test_support::server(folder, content).await
}
