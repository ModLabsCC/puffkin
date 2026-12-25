use std::borrow::Cow;
use std::sync::PoisonError;

use puffkin_data::translation;
use puffkin_util::PermissionLvl;
use puffkin_util::permission::{Permission, PermissionDefault, PermissionRegistry};
use puffkin_util::text::TextComponent;
use puffkin_util::text::click::ClickEvent;
use puffkin_util::text::color::{NamedColor, RGBColor};
use puffkin_util::text::hover::HoverEvent;

use puffkin_core::command::argument_builder::{ArgumentBuilder, argument, command, literal};
use puffkin_core::command::argument_types::entity::EntityArgumentType;
use puffkin_core::command::argument_types::hex_color::HexColorArgumentType;
use puffkin_core::command::argument_types::identifier::IdentifierArgumentType;
use puffkin_core::command::argument_types::team_color::TeamColorArgumentType;
use puffkin_core::command::context::command_context::CommandContext;
use puffkin_core::command::errors::command_syntax_error::CommandSyntaxError;
use puffkin_core::command::errors::error_types::CommandErrorType;
use puffkin_core::command::node::dispatcher::CommandDispatcher;
use puffkin_core::command::node::{CommandExecutor, CommandExecutorResult};
use puffkin_core::entity::EntityBase;
use puffkin_core::world::waypoints::LocatorBarIcon;

const DESCRIPTION: &str = "List or modify waypoints.";
const PERMISSION: &str = "minecraft:command.waypoint";

const ERROR_NOT_A_WAYPOINT: CommandErrorType<0> = CommandErrorType::new(
    translation::java::ARGUMENT_WAYPOINT_INVALID,
    translation::java::ARGUMENT_WAYPOINT_INVALID,
);

struct ListExecutor;

impl CommandExecutor for ListExecutor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        let world = context.source.world();
        let dimension = world.dimension.minecraft_name;
        let transmitters = world.waypoints.transmitters(world);
        if transmitters.is_empty() {
            context.source.send_feedback(
                puffkin_macros::translate_cross!(
                    translation::java::COMMANDS_WAYPOINT_LIST_EMPTY,
                    translation::java::COMMANDS_WAYPOINT_LIST_EMPTY,
                    TextComponent::text(dimension)
                ),
                false,
            );
            return Ok(0);
        }

        let mut names = TextComponent::empty();
        for (index, transmitter) in transmitters.iter().enumerate() {
            if index > 0 {
                names = names.add_child(TextComponent::text(", ").color_named(NamedColor::Gray));
            }
            names = names.add_child(waypoint_name(transmitter.as_ref(), dimension));
        }
        context.source.send_feedback(
            puffkin_macros::translate_cross!(
                translation::java::COMMANDS_WAYPOINT_LIST_SUCCESS,
                translation::java::COMMANDS_WAYPOINT_LIST_SUCCESS,
                TextComponent::text(transmitters.len().to_string()),
                TextComponent::text(dimension),
                names
            ),
            false,
        );
        Ok(transmitters.len() as i32)
    }
}

/// The name in the color of the waypoint. A click suggests the command to teleport there.
fn waypoint_name(transmitter: &dyn EntityBase, dimension: &str) -> TextComponent {
    let pos = transmitter.get_entity().block_pos.load().0;
    let color = transmitter.get_living_entity().and_then(|living| {
        living
            .locator_bar_icon
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .color
    });
    transmitter
        .get_display_name()
        .click_event(ClickEvent::SuggestCommand {
            command: Cow::from(format!(
                "/execute in {dimension} run tp @s {} {} {}",
                pos.x, pos.y, pos.z
            )),
        })
        .hover_event(HoverEvent::show_text(TextComponent::translate_cross(
            translation::java::CHAT_COORDINATES_TOOLTIP,
            translation::java::CHAT_COORDINATES_TOOLTIP,
            [],
        )))
        .color_rgb(color.unwrap_or(RGBColor::new(u8::MAX, u8::MAX, u8::MAX)))
}

/// Changes the icon of the `waypoint` argument. The locator bars follow on the next tick.
fn modify_icon(
    context: &CommandContext,
    modify: impl FnOnce(&mut LocatorBarIcon),
) -> Result<(), CommandSyntaxError> {
    let entity = EntityArgumentType::get_entity(context, "waypoint")?;
    let living = entity
        .get_living_entity()
        .ok_or_else(|| ERROR_NOT_A_WAYPOINT.create_without_context())?;
    let mut icon = living
        .locator_bar_icon
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    modify(&mut icon);
    Ok(())
}

enum ColorAction {
    Named,
    Hex,
    Reset,
}

struct ColorExecutor(ColorAction);

impl CommandExecutor for ColorExecutor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        let (color, name) = match self.0 {
            ColorAction::Named => {
                let color = TeamColorArgumentType::get(context, "color")?;
                let name = TextComponent::text(color.name()).color_named(color);
                (color.to_rgb(), name)
            }
            ColorAction::Hex => {
                let color = HexColorArgumentType::get(context, "color")?;
                let hex = format!("{:02X}{:02X}{:02X}", color.red, color.green, color.blue);
                (color, TextComponent::text(hex).color_rgb(color))
            }
            ColorAction::Reset => {
                modify_icon(context, |icon| icon.color = None)?;
                context.source.send_feedback(
                    puffkin_macros::translate_cross!(
                        translation::java::COMMANDS_WAYPOINT_MODIFY_COLOR_RESET,
                        translation::java::COMMANDS_WAYPOINT_MODIFY_COLOR_RESET
                    ),
                    false,
                );
                return Ok(0);
            }
        };
        modify_icon(context, |icon| icon.color = Some(color))?;
        context.source.send_feedback(
            puffkin_macros::translate_cross!(
                translation::java::COMMANDS_WAYPOINT_MODIFY_COLOR,
                translation::java::COMMANDS_WAYPOINT_MODIFY_COLOR,
                name
            ),
            false,
        );
        Ok(0)
    }
}

enum StyleAction {
    Set,
    Reset,
}

struct StyleExecutor(StyleAction);

impl CommandExecutor for StyleExecutor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        let style = match self.0 {
            StyleAction::Set => IdentifierArgumentType::get(context, "style")?.to_string(),
            StyleAction::Reset => LocatorBarIcon::DEFAULT_STYLE.to_string(),
        };
        modify_icon(context, |icon| icon.set_style(&style))?;
        context.source.send_feedback(
            puffkin_macros::translate_cross!(
                translation::java::COMMANDS_WAYPOINT_MODIFY_STYLE,
                translation::java::COMMANDS_WAYPOINT_MODIFY_STYLE
            ),
            false,
        );
        Ok(0)
    }
}

pub fn register(dispatcher: &mut CommandDispatcher, registry: &PermissionRegistry) {
    registry.register_permission_or_panic(Permission::new(
        PERMISSION,
        DESCRIPTION,
        PermissionDefault::Op(PermissionLvl::Two),
    ));

    let color_node = literal("color")
        .then(argument("color", TeamColorArgumentType).executes(ColorExecutor(ColorAction::Named)))
        .then(literal("hex").then(
            argument("color", HexColorArgumentType).executes(ColorExecutor(ColorAction::Hex)),
        ))
        .then(literal("reset").executes(ColorExecutor(ColorAction::Reset)));

    let style_node = literal("style")
        .then(literal("reset").executes(StyleExecutor(StyleAction::Reset)))
        .then(literal("set").then(
            argument("style", IdentifierArgumentType).executes(StyleExecutor(StyleAction::Set)),
        ));

    let modify_node = literal("modify").then(
        argument("waypoint", EntityArgumentType::Entity)
            .then(color_node)
            .then(style_node),
    );

    dispatcher.register(
        command("waypoint", DESCRIPTION)
            .requires(PERMISSION)
            .then(literal("list").executes(ListExecutor))
            .then(modify_node),
    );
}
