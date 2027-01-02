use puffkin_data::translation;
use puffkin_util::PermissionLvl;
use puffkin_util::permission::{Permission, PermissionDefault, PermissionRegistry};
use puffkin_util::text::TextComponent;
use tracing::{error, warn};

use puffkin_core::command::argument_builder::{ArgumentBuilder, command, literal};
use puffkin_core::command::context::command_context::CommandContext;
use puffkin_core::command::node::dispatcher::CommandDispatcher;
use puffkin_core::command::node::{CommandExecutor, CommandExecutorResult};
use puffkin_core::net::services::{By, tell_saved};

const DESCRIPTION: &str = "Saves the server to disk.";

const PERMISSION: &str = "minecraft:command.save-all";

struct SaveAllExecutor;

impl CommandExecutor for SaveAllExecutor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        context.source.send_feedback(
            TextComponent::translate_cross(
                translation::java::COMMANDS_SAVE_SAVING,
                translation::bedrock::COMMANDS_SAVE_START,
                [],
            ),
            false,
        );

        let server_arc = context.server().clone();
        let server_clone = server_arc.clone();
        let source = context.source.clone();
        server_arc.spawn_task(async move {
            if let Err(err) = server_clone.save_all().await {
                error!("Failed to save server data: {err}");
                source.send_error(TextComponent::translate_cross(
                    translation::java::COMMANDS_SAVE_FAILED,
                    translation::bedrock::COMMANDS_SAVE_FAILED,
                    [],
                ));
            } else {
                source.send_feedback(
                    TextComponent::translate_cross(
                        translation::java::COMMANDS_SAVE_SUCCESS,
                        translation::bedrock::COMMANDS_SAVE_SUCCESS,
                        [],
                    ),
                    true,
                );
                let by = source.player_or_err().ok().map(|player| By {
                    id: player.gameprofile.id,
                    name: player.gameprofile.name.clone(),
                });
                let services = &server_clone.advanced_config.plugins.services;
                for said in tell_saved(services, by).await {
                    match said {
                        Ok(message) if message.is_empty() => {}
                        Ok(message) => source.send_feedback(TextComponent::text(message), false),
                        Err(problem) => {
                            warn!("Nobody else knows that the server was saved: {problem}");
                            source.send_error(TextComponent::text(problem));
                        }
                    }
                }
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
        command("save-all", DESCRIPTION)
            .requires(PERMISSION)
            .executes(SaveAllExecutor)
            .then(literal("flush").executes(SaveAllExecutor)),
    );
}
