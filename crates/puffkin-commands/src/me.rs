use puffkin_data::world::EMOTE_COMMAND;
use puffkin_util::PermissionLvl;
use puffkin_util::permission::{Permission, PermissionDefault, PermissionRegistry};
use puffkin_util::text::TextComponent;
use tracing::info;

use puffkin_core::command::argument_builder::{ArgumentBuilder, argument, command};
use puffkin_core::command::argument_types::message::MessageArgumentType;
use puffkin_core::command::context::command_context::CommandContext;
use puffkin_core::command::node::dispatcher::CommandDispatcher;
use puffkin_core::command::node::{CommandExecutor, CommandExecutorResult};

const DESCRIPTION: &str = "Broadcasts a narrative message about yourself.";
const PERMISSION: &str = "minecraft:command.me";

struct MeExecutor;

impl CommandExecutor for MeExecutor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        let msg = MessageArgumentType::get(context, "action")?;
        let sender = &context.source;
        let server = sender.server();

        // Vanilla's `PlayerList#broadcastChatMessage` writes the decorated emote to the server log
        // through `MinecraftServer#logChatMessage`. Log the message plugins accepted: not at all
        // when `ServerBroadcastEvent` cancels the broadcast, and with their edits otherwise.
        if let Some((message, sender)) =
            server.broadcast_message(&msg, &context.source.display_name, EMOTE_COMMAND, None)
        {
            info!(
                "{}",
                TextComponent::translate_cross(
                    "chat.type.emote",
                    "chat.type.emote",
                    [sender, message]
                )
                .to_pretty_console()
            );
        }

        Ok(1)
    }
}

pub fn register(dispatcher: &mut CommandDispatcher, registry: &PermissionRegistry) {
    registry.register_permission_or_panic(Permission::new(
        PERMISSION,
        DESCRIPTION,
        PermissionDefault::Op(PermissionLvl::Zero),
    ));

    dispatcher.register(
        command("me", DESCRIPTION)
            .requires(PERMISSION)
            .then(argument("action", MessageArgumentType).executes(MeExecutor)),
    );
}
