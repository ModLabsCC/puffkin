use std::sync::Arc;

use puffkin_core::server::Server;
pub use puffkin_test_support::*;
use puffkin_world::world_info::WorldInfoError;

pub async fn server(folder: &tempfile::TempDir) -> Result<Arc<Server>, WorldInfoError> {
    puffkin_test_support::server(folder, puffkin::CONTENT).await
}
