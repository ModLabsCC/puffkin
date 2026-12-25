#![allow(
    clippy::too_many_lines,
    clippy::manual_let_else,
    clippy::map_unwrap_or,
    clippy::option_if_let_else,
    clippy::trivially_copy_pass_by_ref,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::cast_possible_truncation,
    clippy::missing_const_for_fn,
    clippy::redundant_closure_for_method_calls
)]

use puffkin_data::translation;
use puffkin_nbt::compound::NbtCompound;
use puffkin_nbt::tag::NbtTag;
use puffkin_util::PermissionLvl;
use puffkin_util::permission::{Permission, PermissionDefault, PermissionRegistry};
use puffkin_util::text::TextComponent;

use puffkin_core::command::argument_builder::{ArgumentBuilder, argument, command, literal};
use puffkin_core::command::argument_types::coordinates::block_pos::BlockPosArgumentType;
use puffkin_core::command::argument_types::core::double::DoubleArgumentType;
use puffkin_core::command::argument_types::core::integer::IntegerArgumentType;
use puffkin_core::command::argument_types::entity::EntityArgumentType;
use puffkin_core::command::argument_types::identifier::IdentifierArgumentType;
use puffkin_core::command::argument_types::nbt::{NbtCompoundArgumentType, NbtTagArgumentType};
use puffkin_core::command::argument_types::nbt_path::{
    ERROR_DATA_TOO_DEEP, NbtPath, NbtPathArgumentType, is_too_deep,
};
use puffkin_core::command::context::command_context::CommandContext;
use puffkin_core::command::data_accessor::{
    BlockDataAccessor, DataAccessor, EntityDataAccessor, StorageDataAccessor,
};
use puffkin_core::command::errors::command_syntax_error::CommandSyntaxError;
use puffkin_core::command::errors::error_types::CommandErrorType;
use puffkin_core::command::node::dispatcher::CommandDispatcher;
use puffkin_core::command::node::{CommandExecutor, CommandExecutorResult};

const DESCRIPTION: &str = "Queries or modifies NBT data of entities, blocks, and storages.";
const PERMISSION: &str = "minecraft:command.data";

pub const ERROR_MERGE_UNCHANGED: CommandErrorType<0> = CommandErrorType::new(
    translation::java::COMMANDS_DATA_MERGE_FAILED,
    translation::java::COMMANDS_DATA_MERGE_FAILED,
);

pub const ERROR_GET_NOT_NUMBER: CommandErrorType<1> = CommandErrorType::new(
    translation::java::COMMANDS_DATA_GET_INVALID,
    translation::java::COMMANDS_DATA_GET_INVALID,
);

pub const ERROR_GET_NON_EXISTENT: CommandErrorType<1> = CommandErrorType::new(
    translation::java::COMMANDS_DATA_GET_UNKNOWN,
    translation::java::COMMANDS_DATA_GET_UNKNOWN,
);

pub const ERROR_MULTIPLE_TAGS: CommandErrorType<0> = CommandErrorType::new(
    translation::java::COMMANDS_DATA_GET_MULTIPLE,
    translation::java::COMMANDS_DATA_GET_MULTIPLE,
);

pub const ERROR_EXPECTED_OBJECT: CommandErrorType<1> = CommandErrorType::new(
    translation::java::COMMANDS_DATA_MODIFY_EXPECTED_OBJECT,
    translation::java::COMMANDS_DATA_MODIFY_EXPECTED_OBJECT,
);

pub const ERROR_EXPECTED_VALUE: CommandErrorType<1> = CommandErrorType::new(
    translation::java::COMMANDS_DATA_MODIFY_EXPECTED_VALUE,
    translation::java::COMMANDS_DATA_MODIFY_EXPECTED_VALUE,
);

pub const ERROR_INVALID_SUBSTRING: CommandErrorType<2> = CommandErrorType::new(
    translation::java::COMMANDS_DATA_MODIFY_INVALID_SUBSTRING,
    translation::java::COMMANDS_DATA_MODIFY_INVALID_SUBSTRING,
);

pub fn get_single_tag(
    path: &NbtPath,
    accessor: &dyn DataAccessor,
) -> Result<NbtTag, CommandSyntaxError> {
    let data = accessor.get_data()?;
    let root = NbtTag::Compound(data);
    let tags = path.get(&root)?;
    match tags.len() {
        0 => Err(ERROR_GET_NON_EXISTENT
            .create_without_context(TextComponent::text(path.as_str().to_string()))),
        1 => Ok(tags.into_iter().next().unwrap()),
        _ => Err(ERROR_MULTIPLE_TAGS.create_without_context()),
    }
}

fn get_as_text(tag: &NbtTag) -> Result<String, CommandSyntaxError> {
    match tag {
        NbtTag::String(s) => Ok(s.to_string()),
        NbtTag::Byte(b) => Ok(b.to_string()),
        NbtTag::Short(s) => Ok(s.to_string()),
        NbtTag::Int(i) => Ok(i.to_string()),
        NbtTag::Long(l) => Ok(l.to_string()),
        NbtTag::Float(f) => Ok(f.to_string()),
        NbtTag::Double(d) => Ok(d.to_string()),
        _ => {
            Err(ERROR_EXPECTED_VALUE
                .create_without_context(TextComponent::text(format!("{tag:?}"))))
        }
    }
}

fn substring(input: &str, start: i32, end: Option<i32>) -> Result<String, CommandSyntaxError> {
    let len = input.chars().count() as i32;
    let abs_start = if start >= 0 { start } else { len + start };
    let abs_end = match end {
        Some(e) => {
            if e >= 0 {
                e
            } else {
                len + e
            }
        }
        None => len,
    };
    if abs_start >= 0 && abs_end <= len && abs_start <= abs_end {
        let chars: Vec<char> = input.chars().collect();
        Ok(chars[(abs_start as usize)..(abs_end as usize)]
            .iter()
            .collect())
    } else {
        Err(ERROR_INVALID_SUBSTRING.create_without_context(
            TextComponent::text(start.to_string()),
            TextComponent::text(end.unwrap_or(len).to_string()),
        ))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TargetKind {
    Entity,
    Block,
    Storage,
}

impl TargetKind {
    pub fn access(
        &self,
        context: &CommandContext,
        prefix: &str,
    ) -> Result<Box<dyn DataAccessor>, CommandSyntaxError> {
        match self {
            Self::Entity => {
                let entity = EntityArgumentType::get_entity(context, prefix)?;
                Ok(Box::new(EntityDataAccessor::new(entity)))
            }
            Self::Block => {
                let pos = BlockPosArgumentType::get_loaded_block_pos(context, prefix)?;
                let world = context.world().clone();
                let accessor = BlockDataAccessor::new(pos, world)?;
                Ok(Box::new(accessor))
            }
            Self::Storage => {
                let id = context.get_argument::<puffkin_util::identifier::Identifier>(prefix)?;
                let server = context.server().clone();
                Ok(Box::new(StorageDataAccessor::new(id.to_string(), server)))
            }
        }
    }
}

// ---------------- EXECUTION LOGIC ----------------

fn execute_get(
    context: &CommandContext,
    target_kind: TargetKind,
    has_path: bool,
    has_scale: bool,
) -> CommandExecutorResult {
    let accessor = target_kind.access(context, "target")?;
    if !has_path {
        let data = accessor.get_data()?;
        let result = data.child_tags.len() as i32;
        context
            .source
            .send_feedback(accessor.get_print_success(&NbtTag::Compound(data)), false);
        return Ok(result);
    }

    let path = context.get_argument::<NbtPath>("path")?;
    if has_scale {
        let scale = DoubleArgumentType::get(context, "scale")?;
        let tag = get_single_tag(path, accessor.as_ref())?;
        let num = match &tag {
            NbtTag::Byte(b) => *b as f64,
            NbtTag::Short(s) => *s as f64,
            NbtTag::Int(i) => *i as f64,
            NbtTag::Long(l) => *l as f64,
            NbtTag::Float(f) => *f as f64,
            NbtTag::Double(d) => *d,
            _ => {
                return Err(ERROR_GET_NOT_NUMBER
                    .create_without_context(TextComponent::text(path.as_str().to_string())));
            }
        };
        let result = (num * scale).floor() as i32;
        context.source.send_feedback(
            accessor.get_print_scaled_success(path, scale, result),
            false,
        );
        return Ok(result);
    }

    let tag = get_single_tag(path, accessor.as_ref())?;
    let result = match &tag {
        NbtTag::Byte(b) => *b as i32,
        NbtTag::Short(s) => *s as i32,
        NbtTag::Int(i) => *i,
        NbtTag::Long(l) => *l as i32,
        NbtTag::Float(f) => f.floor() as i32,
        NbtTag::Double(d) => d.floor() as i32,
        NbtTag::ByteArray(arr) => arr.len() as i32,
        NbtTag::IntArray(arr) => arr.len() as i32,
        NbtTag::LongArray(arr) => arr.len() as i32,
        NbtTag::String(s) => s.len() as i32,
        NbtTag::List(list) => list.len() as i32,
        NbtTag::Compound(compound) => compound.child_tags.len() as i32,
        NbtTag::End => {
            return Err(ERROR_GET_NON_EXISTENT
                .create_without_context(TextComponent::text(path.as_str().to_string())));
        }
    };
    context
        .source
        .send_feedback(accessor.get_print_success(&tag), false);
    Ok(result)
}

fn execute_merge(context: &CommandContext, target_kind: TargetKind) -> CommandExecutorResult {
    let accessor = target_kind.access(context, "target")?;
    let nbt = NbtCompoundArgumentType::get(context, "nbt")?.clone();
    if is_too_deep(&NbtTag::Compound(nbt.clone()), 0) {
        return Err(ERROR_DATA_TOO_DEEP.create_without_context());
    }
    let old = accessor.get_data()?;
    let mut updated = old.clone();
    updated.merge(&nbt);
    if old == updated {
        return Err(ERROR_MERGE_UNCHANGED.create_without_context());
    }
    accessor.set_data(&updated)?;
    context
        .source
        .send_feedback(accessor.get_modified_success(), true);
    Ok(1)
}

fn execute_remove(context: &CommandContext, target_kind: TargetKind) -> CommandExecutorResult {
    let accessor = target_kind.access(context, "target")?;
    let path = context.get_argument::<NbtPath>("path")?;
    let old = accessor.get_data()?;
    let mut root = NbtTag::Compound(old.clone());
    let count = path.remove(&mut root);
    if count == 0 {
        return Err(ERROR_MERGE_UNCHANGED.create_without_context());
    }
    let NbtTag::Compound(data) = root else {
        return Err(ERROR_MERGE_UNCHANGED.create_without_context());
    };
    let removed: Vec<Box<str>> = old
        .child_tags
        .into_keys()
        .filter(|key| !data.has(key))
        .collect();
    accessor.remove_data(&data, &removed)?;
    context
        .source
        .send_feedback(accessor.get_modified_success(), true);
    Ok(count)
}

#[derive(Clone, Copy)]
pub enum ModifyMode {
    Insert(i32),
    Prepend,
    Append,
    Set,
    Merge,
}

#[derive(Clone, Copy)]
pub enum SourceMode {
    From {
        has_path: bool,
    },
    String {
        has_path: bool,
        has_start: bool,
        has_end: bool,
    },
    Value,
}

fn resolve_source_tags(
    context: &CommandContext,
    source_kind: Option<TargetKind>,
    source_mode: SourceMode,
) -> Result<Vec<NbtTag>, CommandSyntaxError> {
    match source_mode {
        SourceMode::Value => {
            let val = NbtTagArgumentType::get(context, "value")?.clone();
            Ok(vec![val])
        }
        SourceMode::From { has_path } => {
            let source_accessor = source_kind.unwrap().access(context, "source")?;
            let data = source_accessor.get_data()?;
            if has_path {
                let source_path = context.get_argument::<NbtPath>("sourcePath")?;
                source_path.get(&NbtTag::Compound(data))
            } else {
                Ok(vec![NbtTag::Compound(data)])
            }
        }
        SourceMode::String {
            has_path,
            has_start,
            has_end,
        } => {
            let source_accessor = source_kind.unwrap().access(context, "source")?;
            let data = source_accessor.get_data()?;
            let tags = if has_path {
                let source_path = context.get_argument::<NbtPath>("sourcePath")?;
                source_path.get(&NbtTag::Compound(data))?
            } else {
                vec![NbtTag::Compound(data)]
            };

            let start = if has_start {
                IntegerArgumentType::get(context, "start")?
            } else {
                0
            };
            let end = if has_end {
                Some(IntegerArgumentType::get(context, "end")?)
            } else {
                None
            };

            let mut string_tags = Vec::with_capacity(tags.len());
            for tag in tags {
                let text = get_as_text(&tag)?;
                let sub = substring(&text, start, end)?;
                string_tags.push(NbtTag::String(sub.into_boxed_str()));
            }
            Ok(string_tags)
        }
    }
}

fn expect_object(tag: &NbtTag) -> Result<&NbtCompound, CommandSyntaxError> {
    match tag {
        NbtTag::Compound(compound) => Ok(compound),
        _ => {
            Err(ERROR_EXPECTED_OBJECT.create_without_context(TextComponent::text(tag.to_string())))
        }
    }
}

fn execute_modify(
    context: &CommandContext,
    target_kind: TargetKind,
    modify_mode: ModifyMode,
    source_kind: Option<TargetKind>,
    source_mode: SourceMode,
) -> CommandExecutorResult {
    let target_accessor = target_kind.access(context, "target")?;
    let target_path = context.get_argument::<NbtPath>("targetPath")?;
    let mut target_data = target_accessor.get_data()?;
    let mut root = NbtTag::Compound(target_data.clone());
    let source_tags = resolve_source_tags(context, source_kind, source_mode)?;

    let result = match modify_mode {
        ModifyMode::Insert(idx) => target_path.insert(idx, &mut root, &source_tags)?,
        ModifyMode::Prepend => target_path.insert(0, &mut root, &source_tags)?,
        ModifyMode::Append => target_path.insert(-1, &mut root, &source_tags)?,
        ModifyMode::Set => {
            let last_tag = source_tags.last().cloned().unwrap_or(NbtTag::End);
            target_path.set(&mut root, last_tag)?
        }
        ModifyMode::Merge => {
            let mut combined = NbtCompound::new();
            for tag in &source_tags {
                if is_too_deep(tag, 0) {
                    return Err(ERROR_DATA_TOO_DEEP.create_without_context());
                }
                combined.merge(expect_object(tag)?);
            }

            let targets =
                target_path.get_or_create(&mut root, || NbtTag::Compound(NbtCompound::new()))?;
            let mut changed = 0;
            for target in targets {
                let mut merged = expect_object(target)?.clone();
                merged.merge(&combined);
                let merged = NbtTag::Compound(merged);
                if *target != merged {
                    *target = merged;
                    changed += 1;
                }
            }
            changed
        }
    };

    if result == 0 {
        return Err(ERROR_MERGE_UNCHANGED.create_without_context());
    }

    if let NbtTag::Compound(new_compound) = root {
        target_data = new_compound;
    }
    target_accessor.set_data(&target_data)?;
    context
        .source
        .send_feedback(target_accessor.get_modified_success(), true);
    Ok(result)
}

// ---------------- EXECUTOR STRUCTS ----------------

struct GetExecutor {
    target_kind: TargetKind,
    has_path: bool,
    has_scale: bool,
}

impl CommandExecutor for GetExecutor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        execute_get(context, self.target_kind, self.has_path, self.has_scale)
    }
}

struct MergeExecutor {
    target_kind: TargetKind,
}

impl CommandExecutor for MergeExecutor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        execute_merge(context, self.target_kind)
    }
}

struct RemoveExecutor {
    target_kind: TargetKind,
}

impl CommandExecutor for RemoveExecutor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        execute_remove(context, self.target_kind)
    }
}

struct ModifyExecutor {
    target_kind: TargetKind,
    modify_mode: ModifyMode,
    source_kind: Option<TargetKind>,
    source_mode: SourceMode,
}

impl CommandExecutor for ModifyExecutor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        let modify_mode = match self.modify_mode {
            ModifyMode::Insert(_) => {
                let idx = IntegerArgumentType::get(context, "index")?;
                ModifyMode::Insert(idx)
            }
            other => other,
        };
        execute_modify(
            context,
            self.target_kind,
            modify_mode,
            self.source_kind,
            self.source_mode,
        )
    }
}

// ---------------- REGISTRATION ----------------

#[must_use]
pub fn make_target_arg(
    kind: TargetKind,
    name: &'static str,
) -> puffkin_core::command::argument_builder::RequiredArgumentBuilder {
    match kind {
        TargetKind::Entity => argument(name, EntityArgumentType::Entity),
        TargetKind::Block => argument(name, BlockPosArgumentType),
        TargetKind::Storage => argument(name, IdentifierArgumentType),
    }
}

pub fn register(dispatcher: &mut CommandDispatcher, registry: &PermissionRegistry) {
    registry.register_permission_or_panic(Permission::new(
        PERMISSION,
        DESCRIPTION,
        PermissionDefault::Op(PermissionLvl::Two),
    ));

    let all_target_kinds = [
        (TargetKind::Entity, "entity"),
        (TargetKind::Block, "block"),
        (TargetKind::Storage, "storage"),
    ];

    let mut data_cmd = command("data", DESCRIPTION).requires(PERMISSION);

    // Merge & Get & Remove
    // Each verb literal is built once and shared across target kinds; `.then()` on `data_cmd`
    // itself replaces same-named children instead of merging them, so building fresh
    // `literal("get")` etc. per target kind would silently drop every kind but the last.
    let mut merge_node = literal("merge");
    let mut get_node = literal("get");
    let mut remove_node = literal("remove");
    for &(target_kind, name) in &all_target_kinds {
        // data merge <target> <nbt>
        merge_node = merge_node.then(literal(name).then(
            make_target_arg(target_kind, "target").then(
                argument("nbt", NbtCompoundArgumentType).executes(MergeExecutor { target_kind }),
            ),
        ));

        // data get <target> [<path>] [<scale>]
        get_node = get_node.then(
            literal(name).then(
                make_target_arg(target_kind, "target")
                    .executes(GetExecutor {
                        target_kind,
                        has_path: false,
                        has_scale: false,
                    })
                    .then(
                        argument("path", NbtPathArgumentType)
                            .executes(GetExecutor {
                                target_kind,
                                has_path: true,
                                has_scale: false,
                            })
                            .then(argument("scale", DoubleArgumentType::any()).executes(
                                GetExecutor {
                                    target_kind,
                                    has_path: true,
                                    has_scale: true,
                                },
                            )),
                    ),
            ),
        );

        // data remove <target> <path>
        remove_node = remove_node.then(literal(name).then(
            make_target_arg(target_kind, "target").then(
                argument("path", NbtPathArgumentType).executes(RemoveExecutor { target_kind }),
            ),
        ));
    }
    data_cmd = data_cmd.then(merge_node).then(get_node).then(remove_node);

    // data modify <target> <targetPath> (insert <index> | prepend | append | set | merge) ...
    let modify_modes = [
        ("insert", ModifyMode::Insert(0)),
        ("prepend", ModifyMode::Prepend),
        ("append", ModifyMode::Append),
        ("set", ModifyMode::Set),
        ("merge", ModifyMode::Merge),
    ];

    let mut modify_node = literal("modify");
    for &(target_kind, target_name) in &all_target_kinds {
        let mut target_path_arg = argument("targetPath", NbtPathArgumentType);

        for &(mod_name, mod_mode) in &modify_modes {
            // `insert` takes its index first, and its value/from/string sources
            // hang under that index: `insert 1 value 9` is a complete command,
            // and `insert value 9` reports the missing index instead of running
            // with a default one (#4360).
            let mod_node = if mod_name == "insert" {
                literal(mod_name).then(add_modify_sources(
                    argument("index", IntegerArgumentType::any()),
                    target_kind,
                    mod_mode,
                    &all_target_kinds,
                ))
            } else {
                add_modify_sources(literal(mod_name), target_kind, mod_mode, &all_target_kinds)
            };

            target_path_arg = target_path_arg.then(mod_node);
        }

        modify_node = modify_node.then(
            literal(target_name).then(make_target_arg(target_kind, "target").then(target_path_arg)),
        );
    }
    data_cmd = data_cmd.then(modify_node);

    dispatcher.register(data_cmd);
}

/// Adds the `<source>` half of a `data modify` mode to `node`: `value <value>`
/// and the `from`/`string` sources, each ending in a `ModifyExecutor`. The
/// node is the mode's literal, or — for `insert` — the index argument that
/// follows it.
fn add_modify_sources<B: ArgumentBuilder>(
    mut node: B,
    target_kind: TargetKind,
    mod_mode: ModifyMode,
    all_target_kinds: &[(TargetKind, &'static str)],
) -> B {
    // value <value>
    node = node.then(
        literal("value").then(
            argument("value", NbtTagArgumentType).executes(ModifyExecutor {
                target_kind,
                modify_mode: mod_mode,
                source_kind: None,
                source_mode: SourceMode::Value,
            }),
        ),
    );

    // `.then()` replaces a child of the same name, so each literal is built once for all sources.
    let mut from_node = literal("from");
    let mut string_node = literal("string");
    for &(source_kind, source_name) in all_target_kinds {
        // from <source> [<sourcePath>]
        from_node = from_node.then(
            literal(source_name).then(
                make_target_arg(source_kind, "source")
                    .executes(ModifyExecutor {
                        target_kind,
                        modify_mode: mod_mode,
                        source_kind: Some(source_kind),
                        source_mode: SourceMode::From { has_path: false },
                    })
                    .then(
                        argument("sourcePath", NbtPathArgumentType).executes(ModifyExecutor {
                            target_kind,
                            modify_mode: mod_mode,
                            source_kind: Some(source_kind),
                            source_mode: SourceMode::From { has_path: true },
                        }),
                    ),
            ),
        );

        // string <source> [<sourcePath>] [<start>] [<end>]
        string_node = string_node.then(
            literal(source_name).then(
                make_target_arg(source_kind, "source")
                    .executes(ModifyExecutor {
                        target_kind,
                        modify_mode: mod_mode,
                        source_kind: Some(source_kind),
                        source_mode: SourceMode::String {
                            has_path: false,
                            has_start: false,
                            has_end: false,
                        },
                    })
                    .then(
                        argument("sourcePath", NbtPathArgumentType)
                            .executes(ModifyExecutor {
                                target_kind,
                                modify_mode: mod_mode,
                                source_kind: Some(source_kind),
                                source_mode: SourceMode::String {
                                    has_path: true,
                                    has_start: false,
                                    has_end: false,
                                },
                            })
                            .then(
                                argument("start", IntegerArgumentType::any())
                                    .executes(ModifyExecutor {
                                        target_kind,
                                        modify_mode: mod_mode,
                                        source_kind: Some(source_kind),
                                        source_mode: SourceMode::String {
                                            has_path: true,
                                            has_start: true,
                                            has_end: false,
                                        },
                                    })
                                    .then(argument("end", IntegerArgumentType::any()).executes(
                                        ModifyExecutor {
                                            target_kind,
                                            modify_mode: mod_mode,
                                            source_kind: Some(source_kind),
                                            source_mode: SourceMode::String {
                                                has_path: true,
                                                has_start: true,
                                                has_end: true,
                                            },
                                        },
                                    )),
                            ),
                    ),
            ),
        );
    }
    node.then(from_node).then(string_node)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use puffkin_core::command::CommandSource;

    #[test]
    fn modify_reads_every_kind_of_source() {
        let mut dispatcher = CommandDispatcher::new();
        register(&mut dispatcher, &PermissionRegistry::default());
        let source = Arc::new(CommandSource::dummy());

        for mode in ["set", "merge", "prepend", "append", "insert -1"] {
            for arguments in [
                "value 9",
                "from storage foo:baz a",
                "from block 0 0 0 a",
                "from entity @s a",
                "string storage foo:baz a 0 2",
                "string block 0 0 0 a 0 2",
                "string entity @s a 0 2",
            ] {
                let input = format!("data modify storage foo:bar a {mode} {arguments}");
                let parsed = dispatcher.parse_input(&input, &source);
                assert!(parsed.errors.is_empty(), "{input}: {:?}", parsed.errors);
                assert_eq!(parsed.reader.remaining_length(), 0, "{input}");
            }
        }

        let missing_index = "data modify storage foo:bar a insert value 9";
        let parsed = dispatcher.parse_input(missing_index, &source);
        assert!(!parsed.errors.is_empty());
    }
}
