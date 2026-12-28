//! `/schematic`

use std::{borrow::Cow, sync::Arc};

use puffkin_command::{
    context::command_context as any_context, source::CommandSource as AnySource,
};
use puffkin_core::{
    command::{
        argument_builder::{ArgumentBuilder, CommandArgumentBuilder, argument, command, literal},
        argument_types::{
            argument_type::{ArgumentType, JavaClientArgumentType},
            coordinates::block_pos::BlockPosArgumentType,
            core::string::StringArgumentType,
            template::{TemplateMirrorArgumentType, TemplateRotationArgumentType},
        },
        context::{command_context::CommandContext, command_source::CommandSource},
        errors::{command_syntax_error::CommandSyntaxError, error_types::LiteralCommandErrorType},
        node::{CommandExecutor, CommandExecutorResult},
        string_reader::StringReader,
        suggestion::suggestions::{Suggestions, SuggestionsBuilder},
    },
    entity::EntityBase,
    server::Server,
};
use puffkin_data::{Mirror, block_properties::HorizontalFacing};
use puffkin_protocol::java::client::play::SuggestionProviders;
use puffkin_util::{
    PermissionLvl,
    math::{position::BlockPos, vector3::Vector3},
    permission::{Permission, PermissionDefault},
    text::{TextComponent, click::ClickEvent, color::NamedColor},
};
use tracing::warn;

use crate::{Action, Schematics, library, paste::Paste, placement::Placement, preview::Preview};

const DESCRIPTION: &str = "Shows and places schematic files.";
const PERMISSION: &str = "puffkin:command.schematic";
/// The most files `/schematic list` names.
const MAX_LISTED: usize = 50;
/// Blocks between a player and a schematic without a position.
const DISTANCE: i32 = 2;

static NOT_FOUND: LiteralCommandErrorType =
    LiteralCommandErrorType::new("There is no such file in the schematics folder");
static NO_PREVIEW: LiteralCommandErrorType =
    LiteralCommandErrorType::new("You have no preview, use /schematic preview first");
static NOTHING_TO_UNDO: LiteralCommandErrorType =
    LiteralCommandErrorType::new("There is no paste to undo");

/// The name of a file in the folder. In quotes if it has spaces or slashes.
struct SchematicArgumentType;

impl<S: AnySource> ArgumentType<S> for SchematicArgumentType {
    type Item = String;

    fn parse(&self, reader: &mut StringReader) -> Result<String, CommandSyntaxError> {
        reader.read_string()
    }

    fn client_side_parser(&self) -> JavaClientArgumentType {
        ArgumentType::<S>::client_side_parser(&StringArgumentType::QuotablePhrase)
    }

    fn list_suggestions(
        &self,
        _: &any_context::CommandContext<S>,
        builder: SuggestionsBuilder,
    ) -> Suggestions {
        let names: Vec<_> = library::files()
            .iter()
            .map(|file| quote(&file.name))
            .collect();
        builder.filter_and_suggest_iter(names).build()
    }

    fn override_suggestion_providers(&self) -> Option<SuggestionProviders> {
        Some(SuggestionProviders::AskServer)
    }
}

/// Puts a name in quotes if a command needs that.
fn quote(name: &str) -> String {
    let is_plain = name
        .chars()
        .all(|char| char.is_ascii_alphanumeric() || "_-.+".contains(char));
    if is_plain {
        name.to_string()
    } else {
        format!("\"{}\"", name.replace('\\', "\\\\").replace('"', "\\\""))
    }
}

#[derive(Clone, Copy)]
enum Subcommand {
    List,
    Load {
        action: Action,
        air: bool,
    },
    /// Places the preview.
    Confirm,
    Move,
    Rotate,
    Flip,
    Air,
    Cancel,
    Undo,
}

#[derive(Clone)]
struct Executor {
    schematics: Arc<Schematics>,
    subcommand: Subcommand,
}

impl CommandExecutor for Executor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        let schematics = &self.schematics;
        let source = &*context.source;
        match self.subcommand {
            Subcommand::List => return Ok(list(source)),
            Subcommand::Load { action, air } => {
                if matches!(action, Action::Preview) {
                    source.player_or_err()?;
                }
                let file = library::find_file(StringArgumentType::get(context, "name")?)
                    .ok_or_else(|| NOT_FOUND.create_without_context())?;
                let origin = BlockPosArgumentType::get_block_pos(context, "pos").ok();
                let placement = Placement {
                    origin: origin.map(|origin| origin.0).unwrap_or_default(),
                    rotation: TemplateRotationArgumentType::get(context, "rotation")
                        .unwrap_or_default(),
                    mirror: TemplateMirrorArgumentType::get(context, "mirror").unwrap_or_default(),
                };
                source.send_message(TextComponent::text(format!("Reading {}...", file.name)));
                schematics.load(
                    source.clone(),
                    file,
                    action,
                    placement,
                    origin.is_some(),
                    air,
                );
            }
            Subcommand::Confirm => {
                let preview = take_preview(schematics, source)?;
                // The same blocks, so the chunks are sent again anyway, with the real ones.
                let (name, blocks) = (preview.name.clone(), preview.blocks.again());
                hide(preview, source);
                schematics.paste(source.clone(), name, blocks);
            }
            Subcommand::Cancel => {
                hide(take_preview(schematics, source)?, source);
                source.send_message(TextComponent::text("The preview is gone"));
            }
            Subcommand::Undo => {
                let undo = schematics
                    .with_session(source, |session| session.undo.pop())
                    .ok_or_else(|| NOTHING_TO_UNDO.create_without_context())?;
                let name = undo.name.clone();
                schematics.start(Paste::undo(undo), source.clone(), name, true);
            }
            Subcommand::Move | Subcommand::Rotate | Subcommand::Flip | Subcommand::Air => {
                let preview = take_preview(schematics, source)?;
                let mut blocks = preview.blocks.again();
                let size = blocks.placement.size(blocks.schematic.size);
                match self.subcommand {
                    Subcommand::Move => {
                        blocks.placement.origin =
                            BlockPosArgumentType::get_block_pos(context, "pos")
                                .map_or_else(|_| in_front_of(source, size), |origin| origin.0);
                    }
                    Subcommand::Rotate => blocks.placement.turn(),
                    Subcommand::Flip => blocks.placement.flip(facing_mirror(source)),
                    _ => blocks.air = !blocks.air,
                }
                let name = preview.name.clone();
                hide(preview, source);
                schematics.show(source, name, blocks);
            }
        }
        Ok(1)
    }
}

fn take_preview(
    schematics: &Schematics,
    source: &CommandSource,
) -> Result<Preview, CommandSyntaxError> {
    schematics
        .with_session(source, |session| session.preview.take())
        .ok_or_else(|| NO_PREVIEW.create_without_context())
}

fn hide(preview: Preview, source: &CommandSource) {
    if let Some(player) = source.as_player() {
        preview.hide(&player);
    }
}

fn list(source: &CommandSource) -> i32 {
    let files = library::files();
    if files.is_empty() {
        source.send_message(TextComponent::text(
            "Put .litematic or .schem files into the schematics folder of the server",
        ));
        return 0;
    }
    let mut message = TextComponent::text(format!("{} schematics:", files.len()));
    for file in files.iter().take(MAX_LISTED) {
        let name = quote(&file.name);
        message = message
            .add_child(TextComponent::text(format!("\n{}", file.name)))
            .add_child(button("Preview", format!("/schematic preview {name}")));
    }
    if files.len() > MAX_LISTED {
        message = message.add_child(TextComponent::text(format!(
            "\n... and {} more",
            files.len() - MAX_LISTED
        )));
    }
    source.send_message(message);
    files.len() as i32
}

/// What a preview shows, with buttons to change it.
pub fn describe(preview: &Preview) -> TextComponent {
    let placement = &preview.blocks.placement;
    let origin = placement.origin;
    let size = placement.size(preview.blocks.schematic.size);
    let air = if preview.blocks.air {
        "Keep blocks where it has air"
    } else {
        "Replace blocks where it has air"
    };
    [
        ("Place", "/schematic paste"),
        ("Move here", "/schematic move"),
        ("Rotate", "/schematic rotate"),
        ("Flip", "/schematic flip"),
        (air, "/schematic air"),
        ("Cancel", "/schematic cancel"),
    ]
    .into_iter()
    .fold(
        TextComponent::text(format!(
            "{} at {} {} {}, {} x {} x {} blocks\n",
            preview.name, origin.x, origin.y, origin.z, size.x, size.y, size.z
        )),
        |message, (label, command)| message.add_child(button(label, command)),
    )
}

pub fn button(label: &str, command: impl Into<Cow<'static, str>>) -> TextComponent {
    TextComponent::text(format!(" [{label}]"))
        .color_named(NamedColor::Green)
        .click_event(ClickEvent::RunCommand {
            command: command.into(),
        })
}

/// The lowest corner of a box with this size in front of a player, or at the position of
/// everyone else.
pub fn in_front_of(source: &CommandSource, size: Vector3<i32>) -> Vector3<i32> {
    let position = BlockPos::floored_v(source.position).0;
    let Some(player) = source.as_player() else {
        return position;
    };
    let (x, z) = match player.get_entity().get_horizontal_facing() {
        HorizontalFacing::South => (-size.x / 2, DISTANCE),
        HorizontalFacing::West => (-size.x - DISTANCE + 1, -size.z / 2),
        HorizontalFacing::North => (-size.x / 2, -size.z - DISTANCE + 1),
        HorizontalFacing::East => (DISTANCE, -size.z / 2),
    };
    position + Vector3::new(x, 0, z)
}

/// Swaps the front and the back of what the player looks at.
fn facing_mirror(source: &CommandSource) -> Mirror {
    let facing = source
        .as_player()
        .map(|player| player.get_entity().get_horizontal_facing());
    match facing {
        Some(HorizontalFacing::West | HorizontalFacing::East) => Mirror::FrontBack,
        _ => Mirror::LeftRight,
    }
}

pub fn register(server: &Server, schematics: &Arc<Schematics>) {
    let permission = Permission::new(
        PERMISSION,
        DESCRIPTION,
        PermissionDefault::Op(PermissionLvl::Two),
    );
    if let Err(error) = server.permission_manager.register_permission(permission) {
        warn!("Failed to register the permission for schematics: {error}");
    }
    server.command_dispatcher.rcu(|dispatcher| {
        let mut dispatcher = (**dispatcher).clone();
        dispatcher.register(node(schematics));
        Arc::new(dispatcher)
    });
}

fn node(schematics: &Arc<Schematics>) -> CommandArgumentBuilder {
    let run = |subcommand| Executor {
        schematics: schematics.clone(),
        subcommand,
    };
    let load = |action| {
        let load = |air| run(Subcommand::Load { action, air });
        argument("name", SchematicArgumentType)
            .executes(load(true))
            .then(
                argument("pos", BlockPosArgumentType)
                    .executes(load(true))
                    .then(
                        argument("rotation", TemplateRotationArgumentType)
                            .executes(load(true))
                            .then(
                                argument("mirror", TemplateMirrorArgumentType)
                                    .executes(load(true))
                                    .then(literal("without_air").executes(load(false))),
                            ),
                    ),
            )
    };
    command("schematic", DESCRIPTION)
        .requires(PERMISSION)
        .executes(run(Subcommand::List))
        .then(literal("list").executes(run(Subcommand::List)))
        .then(literal("preview").then(load(Action::Preview)))
        .then(
            literal("paste")
                .executes(run(Subcommand::Confirm))
                .then(load(Action::Paste)),
        )
        .then(
            literal("move")
                .executes(run(Subcommand::Move))
                .then(argument("pos", BlockPosArgumentType).executes(run(Subcommand::Move))),
        )
        .then(literal("rotate").executes(run(Subcommand::Rotate)))
        .then(literal("flip").executes(run(Subcommand::Flip)))
        .then(literal("air").executes(run(Subcommand::Air)))
        .then(literal("cancel").executes(run(Subcommand::Cancel)))
        .then(literal("undo").executes(run(Subcommand::Undo)))
}
