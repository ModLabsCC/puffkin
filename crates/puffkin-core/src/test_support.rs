use std::sync::Arc;

use puffkin_world::world_info::WorldInfoError;

use crate::{content::Content, server::Server};

#[path = "../../puffkin-test-support/src/lib.rs"]
mod shared;
pub use shared::*;

pub async fn server(folder: &tempfile::TempDir) -> Result<Arc<Server>, WorldInfoError> {
    shared::server(folder, Content::EMPTY).await
}
