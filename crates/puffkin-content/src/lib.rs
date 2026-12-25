//! Puts the crates with the game's content together. The tests that need all of it are here as well.

use puffkin_core::content::Content;

/// Everything the server gets from the crates built on top of `puffkin-core`.
pub const CONTENT: Content = Content {
    blocks: puffkin_blocks::registry::default_registry,
    items: puffkin_items::default_registry,
    mobs: puffkin_mobs::constructor,
    commands: puffkin_commands::default_dispatcher,
    register_test_functions: puffkin_builtin_tests::ensure_builtin_test_functions_registered,
};
