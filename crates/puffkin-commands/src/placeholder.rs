use puffkin_util::PermissionLvl;
use puffkin_util::permission::{Permission, PermissionDefault, PermissionRegistry};
use puffkin_util::text::TextComponent;

use puffkin_core::command::argument_builder::{ArgumentBuilder, argument, command, literal};
use puffkin_core::command::argument_types::core::string::StringArgumentType;
use puffkin_core::command::argument_types::entity::EntityArgumentType;
use puffkin_core::command::context::command_context::CommandContext;
use puffkin_core::command::node::dispatcher::CommandDispatcher;
use puffkin_core::command::node::{CommandExecutor, CommandExecutorResult};
use puffkin_core::command::resolve_component::resolve_component;
use puffkin_core::placeholder;

const DESCRIPTION: &str = "Shows the placeholders that texts can have.";
const PERMISSION: &str = "puffkin:command.placeholder";

const ARG_PLAYER: &str = "player";
const ARG_TEXT: &str = "text";

struct ListExecutor;

impl CommandExecutor for ListExecutor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        let names = placeholder::names(context.source.server());
        let listed: Vec<_> = names.iter().map(|name| format!("%{name}%")).collect();
        let message = format!("Placeholders ({}): {}", names.len(), listed.join(", "));
        context.source.send_message(TextComponent::text(message));
        Ok(names.len() as i32)
    }
}

struct ParseExecutor;

impl CommandExecutor for ParseExecutor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        let player = EntityArgumentType::get_player(context, ARG_PLAYER)?;
        let text = TextComponent::from_mini_message(StringArgumentType::get(context, ARG_TEXT)?);
        let text = resolve_component(&context.source, &text, Some(player.as_ref()))?;
        let text = placeholder::fill_blocking(context.source.server(), Some(&player), text);
        context.source.send_message(text);
        Ok(1)
    }
}

pub fn register(dispatcher: &mut CommandDispatcher, registry: &PermissionRegistry) {
    registry.register_permission_or_panic(Permission::new(
        PERMISSION,
        DESCRIPTION,
        PermissionDefault::Op(PermissionLvl::Two),
    ));

    dispatcher.register(
        command("placeholder", DESCRIPTION)
            .requires(PERMISSION)
            .then(literal("list").executes(ListExecutor))
            .then(
                literal("parse").then(argument(ARG_PLAYER, EntityArgumentType::Player).then(
                    argument(ARG_TEXT, StringArgumentType::GreedyPhrase).executes(ParseExecutor),
                )),
            ),
    );
}

#[cfg(test)]
mod tests {
    use std::{
        error::Error,
        sync::{Arc, Mutex},
    };

    use puffkin_core::{command::CommandSender, server::recipe::RecipeManager};
    use puffkin_data::dimension::Dimension;
    use puffkin_util::text::TextComponent;

    use crate::test_support;

    /// Selectors take a permission that this player does not have.
    #[tokio::test(flavor = "multi_thread")]
    async fn data_packs_can_show_what_only_the_server_knows() -> Result<(), Box<dyn Error>> {
        let folder = tempfile::tempdir()?;
        let pack = folder.path().join("datapacks/own");
        let texts = pack.join("data/shop/placeholder");
        std::fs::create_dir_all(&texts)?;
        std::fs::write(pack.join("pack.mcmeta"), r#"{"pack":{"description":""}}"#)?;
        std::fs::write(
            texts.join("coins.json"),
            r#"[{"selector":"@s"}," has ",{"score":{"name":"*","objective":"coins"}}]"#,
        )?;
        let server = test_support::server(&folder).await?;
        let packs = ["file/own".to_owned()];
        let recipes = RecipeManager::new();
        (server.datapack_manager).load_all(folder.path(), &packs, &recipes);
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (_player, _peer) = test_support::java_sound_recipient(&server, &world, "Alex")?;

        let answers = Arc::new(Mutex::new(Vec::new()));
        let source = CommandSender::Collector(answers.clone()).into_source(&server);
        let run = |command: &str| {
            answers.lock().unwrap().clear();
            let dispatcher = server.command_dispatcher.load();
            let result = dispatcher.execute_input(command, &source);
            result.map_err(|error| error.message.get_text())?;
            let answers = answers.lock().unwrap();
            let answers = answers.iter().cloned().map(TextComponent::get_text);
            Ok::<_, String>(answers.collect::<Vec<_>>().join("\n"))
        };
        run("scoreboard objectives add coins dummy")?;
        run("scoreboard players set Alex coins 7")?;
        assert_eq!(
            run("placeholder parse Alex <gold>%shop_coins%, 100% sure")?,
            "Alex has 7, 100% sure"
        );
        let listed = run("placeholder list")?;
        for name in ["%player_name%", "%server_online%", "%shop_coins%"] {
            assert!(listed.contains(name), "{listed}");
        }
        server.stop();
        server.shutdown().await;
        Ok(())
    }
}
