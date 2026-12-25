use puffkin_util::PermissionLvl;
use puffkin_util::permission::{Permission, PermissionDefault, PermissionRegistry};
use puffkin_util::text::TextComponent;

use puffkin_core::command::argument_builder::{ArgumentBuilder, command};
use puffkin_core::command::context::command_context::CommandContext;
use puffkin_core::command::node::dispatcher::CommandDispatcher;
use puffkin_core::command::node::{CommandExecutor, CommandExecutorResult};
use puffkin_core::hot_restart;

const DESCRIPTION: &str = "Restarts the server without disconnecting Java players.";
const PERMISSION: &str = "puffkin:command.restart";

struct RestartExecutor;

impl CommandExecutor for RestartExecutor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        context
            .source
            .send_feedback(TextComponent::text("Restarting the server"), true);
        let server = context.server().clone();
        let source = context.source.clone();
        context.server().spawn_task(async move {
            if let Err(err) = hot_restart::request(&server).await {
                source.send_error(TextComponent::text(format!("Cannot restart: {err}")));
            }
        });
        Ok(1)
    }
}

pub fn register(dispatcher: &mut CommandDispatcher, registry: &PermissionRegistry) {
    registry.register_permission_or_panic(Permission::new(
        PERMISSION,
        DESCRIPTION,
        PermissionDefault::Op(PermissionLvl::Four),
    ));

    dispatcher.register(
        command("restart", DESCRIPTION)
            .requires(PERMISSION)
            .executes(RestartExecutor),
    );
}
