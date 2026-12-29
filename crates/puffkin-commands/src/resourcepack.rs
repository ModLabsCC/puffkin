use puffkin_util::PermissionLvl;
use puffkin_util::permission::{Permission, PermissionDefault, PermissionRegistry};
use puffkin_util::text::{TextComponent, color::NamedColor};

use puffkin_core::command::argument_builder::{ArgumentBuilder, argument, command, literal};
use puffkin_core::command::argument_types::entity::EntityArgumentType;
use puffkin_core::command::context::command_context::CommandContext;
use puffkin_core::command::context::command_source::CommandSource;
use puffkin_core::command::node::dispatcher::CommandDispatcher;
use puffkin_core::command::node::{CommandExecutor, CommandExecutorResult};

const DESCRIPTION: &str = "Shows, updates or resends the resource packs.";
const PERMISSION: &str = "puffkin:command.resourcepack";

const ARG_TARGETS: &str = "targets";

/// The packs that players download from somewhere else. Those in the folder are in the log.
async fn list(source: &CommandSource) {
    let Some(remote) = source.server().remote_packs.get() else {
        source.send_message(TextComponent::text(
            "No resource packs from PackForge or from links are set up.",
        ));
        return;
    };
    for pack in &remote.current().await.packs {
        let clients = match (&pack.java, &pack.bedrock) {
            (Some(_), Some(_)) => "Java and Bedrock",
            (Some(_), None) => "only Java",
            (None, Some(_)) => "only Bedrock",
            (None, None) => "not found",
        };
        let required = if pack.required { ", required" } else { "" };
        source.send_message(TextComponent::text(format!(
            "{}: {clients}{required}",
            pack.name
        )));
    }
}

struct ListExecutor;

impl CommandExecutor for ListExecutor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        let source = context.source.clone();
        context
            .server()
            .spawn_task(async move { list(&source).await });
        Ok(1)
    }
}

struct ReloadExecutor;

impl CommandExecutor for ReloadExecutor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        let source = context.source.clone();
        context.server().spawn_task(async move {
            let server = source.server();
            if let Some(remote) = server.remote_packs.get() {
                for problem in remote.refresh(true).await {
                    let problem = TextComponent::text(problem).color_named(NamedColor::Red);
                    source.send_message(problem);
                }
            }
            // Also those in the folder
            server.update_resource_packs().await;
            source.send_feedback(
                TextComponent::text("Java players in the game now get the changed resource packs. Bedrock players get them when they join again."),
                true,
            );
        });
        Ok(1)
    }
}

struct SendExecutor;

impl CommandExecutor for SendExecutor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        let players = EntityArgumentType::get_players(context, ARG_TARGETS)?;
        let count = players.len() as i32;
        let source = context.source.clone();
        context.server().spawn_task(async move {
            let mut sent = 0;
            for player in players {
                if let Some(client) = player.client.java() {
                    client.resend_resource_packs(source.server()).await;
                    sent += 1;
                }
            }
            source.send_feedback(
                TextComponent::text(format!(
                    "Sent the resource packs to {sent} Java players again"
                )),
                true,
            );
        });
        Ok(count)
    }
}

pub fn register(dispatcher: &mut CommandDispatcher, registry: &PermissionRegistry) {
    registry.register_permission_or_panic(Permission::new(
        PERMISSION,
        DESCRIPTION,
        PermissionDefault::Op(PermissionLvl::Two),
    ));

    dispatcher.register(
        command("resourcepack", DESCRIPTION)
            .requires(PERMISSION)
            .executes(ListExecutor)
            .then(literal("reload").executes(ReloadExecutor))
            .then(
                literal("send").then(
                    argument(ARG_TARGETS, EntityArgumentType::Players).executes(SendExecutor),
                ),
            ),
    );
}
