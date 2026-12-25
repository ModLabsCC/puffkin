use std::sync::Arc;

use crate::{content::Content, server::Server, world::World};
use puffkin_data::dimension::Dimension;
use puffkin_world::world_info::WorldInfoError;

#[path = "../../puffkin-test-support/src/lib.rs"]
#[expect(dead_code, reason = "some helpers are only used by the crates above")]
mod shared;
pub use shared::*;

use crate::entity::mob::{Mob, MobEntity};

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

/// A mob without any behaviour of its own.
pub struct ProbeMob(pub MobEntity);

impl Mob for ProbeMob {
    fn get_mob_entity(&self) -> &MobEntity {
        &self.0
    }
}
