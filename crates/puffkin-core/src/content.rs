//! The connection to the crates that hold the game's content.

use puffkin_config::CommandsConfig;
use puffkin_data::entity::EntityType;
use puffkin_util::permission::PermissionManager;

use std::sync::Arc;

use crate::entity::{Entity, EntityBase};
use crate::{
    block::registry::BlockRegistry, command::node::dispatcher::CommandDispatcher,
    item::registry::ItemRegistry,
};

pub type MobConstructor = fn(&EntityType) -> Option<fn(Entity) -> Arc<dyn EntityBase>>;

/// Content that lives in crates built on top of this one.
///
/// The `puffkin-content` crate fills this in, so the server can use the content without depending on it.
#[derive(Clone, Copy)]
pub struct Content {
    /// Creates the behaviour of every block.
    pub blocks: fn() -> Arc<BlockRegistry>,
    /// Creates the behaviour of every item.
    pub items: fn() -> Arc<ItemRegistry>,
    /// Returns how to create a mob of a type, or `None` for everything that is no mob.
    pub mobs: MobConstructor,
    /// Creates the built-in commands and registers their permissions.
    pub commands: fn(&PermissionManager, &CommandsConfig) -> CommandDispatcher,
    /// Registers the functions of the built-in `GameTest`s.
    pub register_test_functions: fn(),
}

impl Content {
    /// A server without any content, for tests that don't need it.
    pub const EMPTY: Self = Self {
        blocks: Arc::default,
        mobs: |_| None,
        items: Arc::default,
        commands: |_, _| CommandDispatcher::new(),
        register_test_functions: || {},
    };
}
