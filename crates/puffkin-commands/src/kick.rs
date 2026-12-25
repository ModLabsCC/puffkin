use puffkin_data::translation;
use puffkin_util::PermissionLvl;
use puffkin_util::permission::{Permission, PermissionDefault, PermissionRegistry};
use puffkin_util::text::TextComponent;
use puffkin_util::text::color::NamedColor;

use puffkin_core::command::argument_builder::{ArgumentBuilder, argument, command};
use puffkin_core::command::argument_types::entity::EntityArgumentType;
use puffkin_core::command::argument_types::message::MessageArgumentType;
use puffkin_core::command::context::command_context::CommandContext;
use puffkin_core::command::node::dispatcher::CommandDispatcher;
use puffkin_core::command::node::{CommandExecutor, CommandExecutorResult};
use puffkin_core::entity::EntityBase;
use puffkin_core::net::DisconnectReason;

const DESCRIPTION: &str = "Kicks the target player from the server.";
const PERMISSION: &str = "minecraft:command.kick";

struct KickExecutor {
    has_reason: bool,
}

impl CommandExecutor for KickExecutor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        let targets = EntityArgumentType::get_players(context, "targets")?;

        let reason = if self.has_reason {
            MessageArgumentType::get(context, "reason")?
        } else {
            TextComponent::translate_cross(
                translation::java::MULTIPLAYER_DISCONNECT_KICKED,
                translation::bedrock::DISCONNECT_KICKED,
                [],
            )
        };

        for target in &targets {
            target.kick(DisconnectReason::Kicked, &reason);

            let feedback = if self.has_reason {
                TextComponent::translate_cross(
                    translation::java::COMMANDS_KICK_SUCCESS,
                    translation::bedrock::COMMANDS_KICK_SUCCESS_REASON,
                    [target.as_ref().get_display_name(), reason.clone()],
                )
            } else {
                TextComponent::translate_cross(
                    translation::java::COMMANDS_KICK_SUCCESS,
                    translation::bedrock::COMMANDS_KICK_SUCCESS,
                    [target.as_ref().get_display_name(), reason.clone()],
                )
            };

            context
                .source
                .send_feedback(feedback.color_named(NamedColor::Blue), true);
        }

        Ok(targets.len() as i32)
    }
}

pub fn register(dispatcher: &mut CommandDispatcher, registry: &PermissionRegistry) {
    registry.register_permission_or_panic(Permission::new(
        PERMISSION,
        DESCRIPTION,
        PermissionDefault::Op(PermissionLvl::Three),
    ));

    dispatcher.register(
        command("kick", DESCRIPTION).requires(PERMISSION).then(
            argument("targets", EntityArgumentType::Players)
                .executes(KickExecutor { has_reason: false })
                .then(
                    argument("reason", MessageArgumentType)
                        .executes(KickExecutor { has_reason: true }),
                ),
        ),
    );
}
