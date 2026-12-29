use puffkin_util::PermissionLvl;
use puffkin_util::permission::{Permission, PermissionDefault, PermissionRegistry};

use puffkin_core::command::argument_builder::{ArgumentBuilder, argument, command};
use puffkin_core::command::argument_types::component::ComponentArgumentType;
use puffkin_core::command::argument_types::entity::EntityArgumentType;
use puffkin_core::command::context::command_context::CommandContext;
use puffkin_core::command::node::dispatcher::CommandDispatcher;
use puffkin_core::command::node::{CommandExecutor, CommandExecutorResult};
use puffkin_core::command::resolve_component::resolve_component;
use puffkin_core::placeholder;

const DESCRIPTION: &str = "Send raw message to players.";
const PERMISSION: &str = "minecraft:command.tellraw";

struct TellRawExecutor;

impl CommandExecutor for TellRawExecutor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        let targets = EntityArgumentType::get_players(context, "targets")?;
        let message = ComponentArgumentType::get(context, "message")?;

        for target in &targets {
            let text = resolve_component(&context.source, &message, Some(target.as_ref()))?;
            let text = placeholder::fill_blocking(context.source.server(), Some(target), text);
            target.send_system_message(&text);
        }

        Ok(targets.len() as i32)
    }
}

pub fn register(dispatcher: &mut CommandDispatcher, registry: &PermissionRegistry) {
    registry.register_permission_or_panic(Permission::new(
        PERMISSION,
        DESCRIPTION,
        PermissionDefault::Op(PermissionLvl::Two),
    ));

    dispatcher.register(
        command("tellraw", DESCRIPTION).requires(PERMISSION).then(
            argument("targets", EntityArgumentType::Players)
                .then(argument("message", ComponentArgumentType).executes(TellRawExecutor)),
        ),
    );
}
