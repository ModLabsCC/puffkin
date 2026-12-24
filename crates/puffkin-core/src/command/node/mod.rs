use crate::command::context::command_context::CommandContext;
use crate::command::context::command_source::CommandSource;

pub use puffkin_command::node::*;

pub mod attached {
    pub use puffkin_command::node::attached::*;
    pub type AttachedNode =
        puffkin_command::node::attached::AttachedNode<crate::command::CommandSource>;
    pub type RootAttachedNode =
        puffkin_command::node::attached::RootAttachedNode<crate::command::CommandSource>;
    pub type LiteralAttachedNode =
        puffkin_command::node::attached::LiteralAttachedNode<crate::command::CommandSource>;
    pub type CommandAttachedNode =
        puffkin_command::node::attached::CommandAttachedNode<crate::command::CommandSource>;
    pub type ArgumentAttachedNode =
        puffkin_command::node::attached::ArgumentAttachedNode<crate::command::CommandSource>;
}

pub mod detached {
    pub use puffkin_command::node::detached::*;
    pub type DetachedNode =
        puffkin_command::node::detached::DetachedNode<crate::command::CommandSource>;
    pub type LiteralDetachedNode =
        puffkin_command::node::detached::LiteralDetachedNode<crate::command::CommandSource>;
    pub type CommandDetachedNode =
        puffkin_command::node::detached::CommandDetachedNode<crate::command::CommandSource>;
    pub type ArgumentDetachedNode =
        puffkin_command::node::detached::ArgumentDetachedNode<crate::command::CommandSource>;
}

pub mod tree {
    pub use puffkin_command::node::tree::*;
    pub type Tree = puffkin_command::node::tree::Tree<crate::command::CommandSource>;
}

pub mod dispatcher {
    pub use puffkin_command::dispatcher::*;
    pub type CommandDispatcher =
        puffkin_command::dispatcher::CommandDispatcher<crate::command::CommandSource>;
}

pub type Command = puffkin_command::node::Command<CommandSource>;
pub type Requirement = puffkin_command::node::Requirement<CommandSource>;
pub type Requirements = puffkin_command::node::Requirements<CommandSource>;
pub type RedirectModifier = puffkin_command::node::RedirectModifier<CommandSource>;
pub type RedirectModifierResult = puffkin_command::node::RedirectModifierResult<CommandSource>;
pub type RedirectModifierExecutor = puffkin_command::node::RedirectModifierExecutor<CommandSource>;

/// A struct implementing this trait is able to run with a given context.
pub trait CommandExecutor: Sync + Send {
    /// Executes this executor for a command.
    fn execute(&self, context: &CommandContext) -> puffkin_command::node::CommandExecutorResult;

    /// See [`puffkin_command::node::CommandExecutor::reports_result`].
    fn reports_result(&self) -> bool {
        true
    }

    /// Whether every run adds an entity to the world. The runs are counted before the first one.
    fn summons_entity(&self) -> bool {
        false
    }
}

pub struct CommandExecutorAdapter<T>(pub T);

impl<T: CommandExecutor> puffkin_command::node::CommandExecutor<CommandSource>
    for CommandExecutorAdapter<T>
{
    fn execute(
        &self,
        context: &puffkin_command::context::command_context::CommandContext<'_, CommandSource>,
    ) -> puffkin_command::node::CommandExecutorResult {
        self.0.execute(context)
    }

    fn reports_result(&self) -> bool {
        self.0.reports_result()
    }

    fn summons_entity(&self) -> bool {
        self.0.summons_entity()
    }
}

pub struct ArcCommandExecutorAdapter(pub std::sync::Arc<dyn CommandExecutor>);

impl puffkin_command::node::CommandExecutor<CommandSource> for ArcCommandExecutorAdapter {
    fn execute(
        &self,
        context: &puffkin_command::context::command_context::CommandContext<'_, CommandSource>,
    ) -> puffkin_command::node::CommandExecutorResult {
        self.0.execute(context)
    }

    fn reports_result(&self) -> bool {
        self.0.reports_result()
    }

    fn summons_entity(&self) -> bool {
        self.0.summons_entity()
    }
}
