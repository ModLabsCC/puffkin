use puffkin_data::packet::CURRENT_MC_VERSION;
use puffkin_util::text::click::ClickEvent;
use puffkin_util::text::hover::HoverEvent;
use puffkin_util::text::{TextComponent, color::NamedColor};
use puffkin_util::translation::get_translation_text;
use std::borrow::Cow;

use puffkin_util::PermissionLvl;
use puffkin_util::permission::{Permission, PermissionDefault, PermissionRegistry};

use puffkin_core::build_info::commit;
use puffkin_core::command::argument_builder::{ArgumentBuilder, command};
use puffkin_core::command::context::command_context::CommandContext;
use puffkin_core::command::node::dispatcher::CommandDispatcher;
use puffkin_core::command::node::{CommandExecutor, CommandExecutorResult};

const DESCRIPTION: &str = "Display information about Puffkin.";
const PERMISSION: &str = "puffkin:command.puffkin";
const CONTRIBUTORS_URL: &str = "https://github.com/Pumpkin-MC/Pumpkin/graphs/contributors";
const CARGO_PKG_VERSION: &str = env!("CARGO_PKG_VERSION");

struct Executor;

impl CommandExecutor for Executor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        let locale = context.source.output.get_locale();
        let profile = if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        };
        let version_string = format!("{CARGO_PKG_VERSION} (Commit: {}/{profile})", commit().hash);
        let mut msg = TextComponent::text("");

        let version_translation = get_translation_text(
            "puffkin:commands.puffkin.version",
            locale,
            vec![TextComponent::text(version_string).0],
        );
        msg = msg.add_child(
            TextComponent::text(version_translation.clone())
                .hover_event(HoverEvent::show_text(TextComponent::text(format!(
                    "Commit: {}\n\nClick to copy version",
                    commit().full_hash
                ))))
                .click_event(ClickEvent::CopyToClipboard {
                    value: Cow::from(version_translation.replace('\n', "")),
                })
                .color_named(NamedColor::Green),
        );

        let desc_translation =
            get_translation_text("puffkin:commands.puffkin.description", locale, vec![]);
        let desc_hover_translation =
            get_translation_text("puffkin:commands.puffkin.description.hover", locale, vec![]);
        msg = msg.add_child(
            TextComponent::text(desc_translation.clone())
                .click_event(ClickEvent::CopyToClipboard {
                    value: Cow::from(desc_translation.replace('\n', "")),
                })
                .hover_event(HoverEvent::show_text(TextComponent::text(
                    desc_hover_translation,
                )))
                .color_named(NamedColor::White),
        );

        let mc_version_translation = get_translation_text(
            "puffkin:commands.puffkin.minecraft_version",
            locale,
            vec![
                TextComponent::text(CURRENT_MC_VERSION.to_string()).0,
                TextComponent::text(CURRENT_MC_VERSION.protocol_version().to_string()).0,
            ],
        );
        let mc_version_hover_translation = get_translation_text(
            "puffkin:commands.puffkin.minecraft_version.hover",
            locale,
            vec![],
        );
        msg = msg.add_child(
            TextComponent::text(mc_version_translation.clone())
                .click_event(ClickEvent::CopyToClipboard {
                    value: Cow::from(mc_version_translation.replace('\n', "")),
                })
                .hover_event(HoverEvent::show_text(TextComponent::text(
                    mc_version_hover_translation,
                )))
                .color_named(NamedColor::Gold),
        );

        msg = msg.add_child(
            TextComponent::text("[Contributors]")
                .click_event(ClickEvent::OpenUrl {
                    url: Cow::from(CONTRIBUTORS_URL),
                })
                .hover_event(HoverEvent::show_text(TextComponent::text(
                    "Click to see who built Pumpkin, which Puffkin started from",
                )))
                .color_named(NamedColor::Yellow)
                .bold()
                .underlined(),
        );

        context.source.send_message(msg);

        Ok(1)
    }
}

pub fn register(dispatcher: &mut CommandDispatcher, registry: &PermissionRegistry) {
    registry.register_permission_or_panic(Permission::new(
        PERMISSION,
        DESCRIPTION,
        PermissionDefault::Op(PermissionLvl::Zero),
    ));

    dispatcher.register_with_aliases(
        command("puffkin", DESCRIPTION)
            .requires(PERMISSION)
            .executes(Executor),
        &["version"],
    );
}
