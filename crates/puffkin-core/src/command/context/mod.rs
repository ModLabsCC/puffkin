pub mod command_context {
    pub use puffkin_command::context::command_context::*;
    pub type CommandContext<'a> =
        puffkin_command::context::CommandContext<'a, crate::command::CommandSource>;
}
pub mod command_source;
pub mod string_range {
    pub use puffkin_command::context::string_range::*;
}
pub use command_context::CommandContext;
pub use puffkin_command::context::*;
