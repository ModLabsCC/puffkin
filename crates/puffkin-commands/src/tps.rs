use puffkin_util::PermissionLvl;
use puffkin_util::permission::{Permission, PermissionDefault, PermissionRegistry};
use puffkin_util::text::{TextComponent, color::NamedColor};

use puffkin_core::command::argument_builder::{ArgumentBuilder, command};
use puffkin_core::command::context::command_context::CommandContext;
use puffkin_core::command::node::dispatcher::CommandDispatcher;
use puffkin_core::command::node::{CommandExecutor, CommandExecutorResult};
use puffkin_core::world::redstone::extra_steps::NORMAL_RATE;

const DESCRIPTION: &str = "Displays the server TPS and MSPT.";
const PERMISSION: &str = "puffkin:command.tps";

pub fn tps_color(tps: f64, max_tps: f64) -> NamedColor {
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
        let color = tps_color(tps, max_tps);

        let mut message = TextComponent::text("TPS: ")
            .add_child(TextComponent::text(format!("{tps:.1}")).color_named(color))
            .add_child(TextComponent::text(" MSPT: "))
            .add_child(TextComponent::text(format!("{mspt:.2}ms")).color_named(color));

        let world = context.source.world();
        let redstone_rate = world.redstone_tick_rate();
        if redstone_rate > NORMAL_RATE {
            let reached = world.reached_redstone_tick_rate();
            let color = tps_color(reached, redstone_rate as f64);
            message = message
                .add_child(TextComponent::text(" Redstone: "))
                .add_child(TextComponent::text(format!("{reached:.1}")).color_named(color))
                .add_child(TextComponent::text(format!(" of {redstone_rate}")));
        }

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
