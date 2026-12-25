use puffkin_util::PermissionLvl;
use puffkin_util::permission::{Permission, PermissionDefault, PermissionRegistry};
use puffkin_util::text::{TextComponent, color::NamedColor};

use puffkin_core::command::argument_builder::{ArgumentBuilder, command};
use puffkin_core::command::context::command_context::CommandContext;
use puffkin_core::command::node::dispatcher::CommandDispatcher;
use puffkin_core::command::node::{CommandExecutor, CommandExecutorResult};

const DESCRIPTION: &str = "Displays the server TPS and MSPT.";
const PERMISSION: &str = "puffkin:command.tps";

pub(super) fn tps_color(tps: f64, max_tps: f64) -> NamedColor {
    if tps >= max_tps * 0.9 {
        NamedColor::Green
    } else if tps >= max_tps * 0.75 {
        NamedColor::Yellow
    } else {
        NamedColor::Red
    }
}

struct TpsExecutor;

impl CommandExecutor for TpsExecutor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        let server = context.source.server();
        let mspt = server.get_mspt();
        let max_tps = f64::from(server.tick_rate_manager.tickrate());
        let tps = server.profiler.tps(&server.tick_rate_manager);
        let tps_color = tps_color(tps, max_tps);

        let message = TextComponent::text("TPS: ")
            .add_child(TextComponent::text(format!("{tps:.1}")).color_named(tps_color))
            .add_child(TextComponent::text(" MSPT: "))
            .add_child(TextComponent::text(format!("{mspt:.2}ms")).color_named(tps_color));

        context.source.send_message(message);

        Ok(tps as i32)
    }
}

pub fn register(dispatcher: &mut CommandDispatcher, registry: &PermissionRegistry) {
    registry.register_permission_or_panic(Permission::new(
        PERMISSION,
        DESCRIPTION,
        PermissionDefault::Op(PermissionLvl::Two),
    ));

    dispatcher.register(
        command("tps", DESCRIPTION)
            .requires(PERMISSION)
            .executes(TpsExecutor),
    );
}
