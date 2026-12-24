//! Puts the plugins' commands into the server's command tree.

use std::{
    borrow::Cow,
    sync::{Arc, Weak},
};

use pumpkin_core::{
    command::{
        CommandContext, CommandDispatcher, CommandExecutor, CommandExecutorResult, CommandSender,
        CommandSource,
        argument_builder::{ArgumentBuilder, argument, literal},
        argument_types::{
            coordinates::{block_pos::BlockPosArgumentType, vec3::Vec3ArgumentType},
            core::{
                bool::BoolArgumentType, double::DoubleArgumentType, float::FloatArgumentType,
                integer::IntegerArgumentType, long::LongArgumentType, string::StringArgumentType,
            },
            entity::EntityArgumentType,
        },
        errors::error_types::DISPATCHER_PARSE_EXCEPTION,
        node::{
            Requirement,
            detached::{CommandDetachedNode, DetachedNode},
        },
        suggestion::{
            provider::SuggestionProvider,
            suggestions::{Suggestions, SuggestionsBuilder},
        },
    },
    entity::EntityBase,
};
use pumpkin_util::{permission::PermissionLvl, text::TextComponent};
use soulshale_abi::commands::{arg, sender};
use soulshale_plugin_host::{Arg, ArgValue, CommandNode, CommandTree, Sender};

use crate::bridge::Bridge;

/// Shown by `/help` for the plugins' commands.
const DESCRIPTION: &str = "A command of a Bukkit plugin.";

/// Registers every command there is now, replacing those registered before.
pub fn register(bridge: &Arc<Bridge>) {
    let trees = bridge.host.command_trees();
    let source = &bridge.context().get_metadata().name;
    bridge.game.server.command_dispatcher.rcu(|dispatcher| {
        let mut dispatcher = CommandDispatcher::clone(dispatcher);
        dispatcher.deactivate_commands_from_source(source);
        for tree in &trees {
            // A plugin's command hides a built-in one only where the host allows it
            if dispatcher.has_command(&tree.root.name) && (tree.hosted || !tree.first_of_name) {
                continue;
            }
            let mut node = root(bridge, tree);
            node.meta.source = Some(source.clone());
            dispatcher.register(node);
        }
        Arc::new(dispatcher)
    });
    bridge.context().reload_commands_for_everyone();
}

/// An argument on the way to a node: its name and type.
type Path = Vec<(String, u32)>;

fn root(bridge: &Arc<Bridge>, tree: &CommandTree) -> CommandDetachedNode {
    let node = &tree.root;
    let mut builder =
        pumpkin_core::command::argument_builder::command(node.name.clone(), DESCRIPTION)
            .requires(requirement(bridge, node));
    if let Some(command) = node.executes {
        builder = builder.executes(Executor::new(bridge, command, &[]));
    }
    for next in &node.children {
        builder = builder.then(child(bridge, next, &Vec::new()));
    }
    builder.into()
}

fn child(bridge: &Arc<Bridge>, node: &CommandNode, path: &Path) -> DetachedNode {
    macro_rules! finish {
        ($builder:expr, $path:expr) => {{
            let mut builder = $builder.requires(requirement(bridge, node));
            if let Some(command) = node.executes {
                builder = builder.executes(Executor::new(bridge, command, $path));
            }
            for next in &node.children {
                builder = builder.then(child(bridge, next, $path));
            }
            builder.into()
        }};
    }
    let Some(kind) = node.argument else {
        return finish!(literal(node.name.clone()), path);
    };
    let mut path = path.clone();
    path.push((node.name.clone(), kind));
    macro_rules! argument_of {
        ($kind:expr) => {{
            let mut builder = argument(node.name.clone(), $kind);
            if let Some(provider) = &node.suggests {
                builder = builder.suggests(Suggester {
                    bridge: Arc::downgrade(bridge),
                    provider: provider.clone(),
                    path: path[..path.len() - 1].to_vec(),
                });
            }
            finish!(builder, &path)
        }};
    }
    let (min, max) = (node.min, node.max);
    match kind {
        arg::BOOL => argument_of!(BoolArgumentType),
        arg::INTEGER => argument_of!(IntegerArgumentType {
            min: min.map_or(i32::MIN, |v| v as i32),
            max: max.map_or(i32::MAX, |v| v as i32),
        }),
        arg::LONG => argument_of!(LongArgumentType {
            min: min.map_or(i64::MIN, |v| v as i64),
            max: max.map_or(i64::MAX, |v| v as i64),
        }),
        arg::FLOAT => argument_of!(FloatArgumentType {
            min: min.map_or(f32::MIN, |v| v as f32),
            max: max.map_or(f32::MAX, |v| v as f32),
        }),
        arg::DOUBLE => argument_of!(DoubleArgumentType {
            min: min.unwrap_or(f64::MIN),
            max: max.unwrap_or(f64::MAX),
        }),
        arg::STRING => argument_of!(StringArgumentType::QuotablePhrase),
        arg::GREEDY_STRING | arg::SIGNED_MESSAGE => {
            argument_of!(StringArgumentType::GreedyPhrase)
        }
        arg::PLAYER => argument_of!(EntityArgumentType::Player),
        arg::PLAYERS => argument_of!(EntityArgumentType::Players),
        arg::ENTITY => argument_of!(EntityArgumentType::Entity),
        arg::ENTITIES => argument_of!(EntityArgumentType::Entities),
        arg::BLOCK_POS => argument_of!(BlockPosArgumentType),
        arg::VEC3 | arg::FINE_POSITION => argument_of!(Vec3ArgumentType::default()),
        _ => argument_of!(StringArgumentType::SingleWord),
    }
}

fn requirement(bridge: &Arc<Bridge>, node: &CommandNode) -> Requirement {
    let bridge = Arc::downgrade(bridge);
    let permission = node.permission.clone();
    let level = node.level;
    Requirement(Arc::new(move |source: &CommandSource| {
        match (&source.output, &permission) {
            (CommandSender::Player(player), Some(permission)) => {
                bridge.upgrade().is_some_and(|bridge| {
                    let operator = player.permission_lvl.load() > PermissionLvl::Zero;
                    let id = player.gameprofile.id.as_u128();
                    bridge.host.has_permission(id, permission, operator)
                })
            }
            (output, None) => output.permission_lvl() as u8 >= level,
            _ => true,
        }
    }))
}

fn sender_of(bridge: &Bridge, source: &CommandSource) -> Sender {
    let (kind, player) = match &source.output {
        CommandSender::Player(player) => (sender::PLAYER, Some(player.gameprofile.id.as_u128())),
        CommandSender::CommandBlock(..) => (sender::COMMAND_BLOCK, None),
        _ => (sender::CONSOLE, None),
    };
    let position = source.position;
    Sender {
        kind,
        player,
        world: source
            .world
            .as_ref()
            .map(|world| bridge.game.handle(world).index),
        pos: [position.x, position.y, position.z],
        answer: 0,
    }
}

fn arguments(context: &CommandContext<'_>, path: &[(String, u32)]) -> Vec<Arg> {
    path.iter()
        .filter_map(|(name, kind)| {
            let value = value(context, name, *kind)?;
            Some(Arg {
                name: name.clone(),
                value,
            })
        })
        .collect()
}

fn value(context: &CommandContext<'_>, name: &str, kind: u32) -> Option<ArgValue> {
    let id = |entity: &Arc<dyn EntityBase>| entity.get_entity().entity_uuid.as_u128();
    Some(match kind {
        arg::BOOL => ArgValue::Bool(*context.get_argument(name).ok()?),
        arg::INTEGER => ArgValue::Integer(i64::from(*context.get_argument::<i32>(name).ok()?)),
        arg::LONG => ArgValue::Long(*context.get_argument(name).ok()?),
        arg::FLOAT => ArgValue::Float(f64::from(*context.get_argument::<f32>(name).ok()?)),
        arg::DOUBLE => ArgValue::Double(*context.get_argument(name).ok()?),
        arg::PLAYER | arg::PLAYERS => ArgValue::Players(
            EntityArgumentType::get_optional_players(context, name)
                .ok()?
                .iter()
                .map(|player| player.gameprofile.id.as_u128())
                .collect(),
        ),
        arg::ENTITY | arg::ENTITIES => ArgValue::Entities(
            EntityArgumentType::get_optional_entities(context, name)
                .ok()?
                .iter()
                .map(id)
                .collect(),
        ),
        arg::BLOCK_POS => {
            let pos = BlockPosArgumentType::get_block_pos(context, name).ok()?.0;
            ArgValue::Pos([pos.x, pos.y, pos.z])
        }
        arg::VEC3 | arg::FINE_POSITION => {
            let pos = Vec3ArgumentType::get_vector3(context, name).ok()?;
            ArgValue::Vec3([pos.x, pos.y, pos.z])
        }
        _ => ArgValue::Text(context.get_argument::<String>(name).ok()?.clone()),
    })
}

struct Executor {
    bridge: Weak<Bridge>,
    command: u64,
    path: Path,
}

impl Executor {
    fn new(bridge: &Arc<Bridge>, command: u64, path: &[(String, u32)]) -> Self {
        Self {
            bridge: Arc::downgrade(bridge),
            command,
            path: path.to_vec(),
        }
    }
}

impl CommandExecutor for Executor {
    fn execute(&self, context: &CommandContext<'_>) -> CommandExecutorResult {
        let failed = |reason: &'static str| {
            DISPATCHER_PARSE_EXCEPTION
                .create_without_context(TextComponent::text(Cow::Borrowed(reason)))
        };
        let bridge = self
            .bridge
            .upgrade()
            .ok_or_else(|| failed("The plugin is not running"))?;
        let sender = sender_of(&bridge, &context.source);
        let arguments = arguments(context, &self.path);
        let line = context.input.trim_start_matches('/').to_owned();
        let command = self.command;
        bridge
            .with_blocking(move |bridge| {
                let mut world = sender.world.and_then(|world| bridge.game.view(world));
                let world = world.as_mut().map(|world| world as _);
                bridge
                    .host
                    .execute_command(command, &sender, &line, &arguments, world)
            })
            .flatten()
            .ok_or_else(|| failed("The command failed, see the server log"))
    }
}

struct Suggester {
    bridge: Weak<Bridge>,
    provider: String,
    path: Path,
}

impl SuggestionProvider for Suggester {
    fn suggest(&self, context: &CommandContext<'_>, builder: SuggestionsBuilder) -> Suggestions {
        let Some(bridge) = self.bridge.upgrade() else {
            return Suggestions::empty();
        };
        let sender = sender_of(&bridge, &context.source);
        let arguments = arguments(context, &self.path);
        let remaining = builder.remaining().to_owned();
        let provider = self.provider.clone();
        let answer = bridge.with_blocking(move |bridge| {
            bridge
                .host
                .suggest_with_rotation(&provider, &sender, &arguments, &remaining, None)
        });
        let Some((offset, words)) = answer else {
            return Suggestions::empty();
        };
        // A plugin completes the last word of a greedy argument
        let start = builder.start + offset;
        let builder = builder.create_offset(start);
        words
            .into_iter()
            .fold(builder, SuggestionsBuilder::suggest)
            .build()
    }
}
