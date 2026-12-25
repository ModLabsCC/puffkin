//! The connection to the crates that hold the game's content.

use puffkin_config::CommandsConfig;
use puffkin_util::permission::PermissionManager;

use crate::command::node::dispatcher::CommandDispatcher;

/// Content that lives in crates built on top of this one.
///
/// The `puffkin` crate fills this in, so the server can use the content without depending on it.
#[derive(Clone, Copy)]
pub struct Content {
    /// Creates the built-in commands and registers their permissions.
    pub commands: fn(&PermissionManager, &CommandsConfig) -> CommandDispatcher,
    /// Registers the functions of the built-in `GameTest`s.
    pub register_test_functions: fn(),
}

impl Content {
    /// A server without any content, for tests that don't need it.
    pub const EMPTY: Self = Self {
        commands: |_, _| CommandDispatcher::new(),
        register_test_functions: || {},
    };
}
