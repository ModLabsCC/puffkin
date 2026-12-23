use pumpkin_command::source::CommandSource as _;
use pumpkin_data::translation;
use pumpkin_nbt::NbtCompound;
use pumpkin_nbt::tag::NbtTag;
use pumpkin_util::PermissionLvl;
use pumpkin_util::permission::{Permission, PermissionDefault, PermissionRegistry};
use pumpkin_util::text::TextComponent;

use crate::command::argument_builder::{
    ArgumentBuilder, LiteralArgumentBuilder, argument, command, literal,
};
use crate::command::argument_types::function::FunctionArgumentType;
use crate::command::argument_types::nbt::NbtCompoundArgumentType;
use crate::command::argument_types::nbt_path::NbtPathArgumentType;
use crate::command::commands::data::{TargetKind, get_single_tag, make_target_arg};
use crate::command::context::command_context::CommandContext;
use crate::command::context::command_source::{CommandSource, ReturnValue};
use crate::command::errors::command_syntax_error::CommandSyntaxError;
use crate::command::errors::error_types::{CommandErrorType, LiteralCommandErrorType};
use crate::command::node::dispatcher::CommandDispatcher;
use crate::command::node::{CommandExecutor, CommandExecutorResult};
use crate::command::suggestion::provider::{SuggestionProvider, SuggestionProviderResult};
use crate::command::suggestion::suggestions::SuggestionsBuilder;
use crate::data::datapack::{
    DatapackManager, FunctionChainGuard, FunctionRunError, ResolvedFunction,
    is_returning_from_function,
};

const DESCRIPTION: &str = "Runs commands found in the corresponding function files.";
const PERMISSION: &str = "minecraft:command.function";

static ERROR_UNKNOWN_FUNCTION: CommandErrorType<1> = CommandErrorType::new(
    translation::java::ARGUMENTS_FUNCTION_UNKNOWN,
    translation::java::ARGUMENTS_FUNCTION_UNKNOWN,
);

static ERROR_ARGUMENT_NOT_COMPOUND: CommandErrorType<1> = CommandErrorType::new(
    translation::java::COMMANDS_FUNCTION_ERROR_ARGUMENT_NOT_COMPOUND,
    translation::java::COMMANDS_FUNCTION_ERROR_ARGUMENT_NOT_COMPOUND,
);

static ERROR_NO_FUNCTIONS: CommandErrorType<1> = CommandErrorType::new(
    translation::java::COMMANDS_FUNCTION_SCHEDULED_NO_FUNCTIONS,
    translation::java::COMMANDS_FUNCTION_SCHEDULED_NO_FUNCTIONS,
);

static ERROR_FUNCTION_INSTANTIATION_FAILURE: CommandErrorType<2> = CommandErrorType::new(
    translation::java::COMMANDS_FUNCTION_INSTANTIATIONFAILURE,
    translation::java::COMMANDS_FUNCTION_INSTANTIATIONFAILURE,
);

static ERROR_CHAIN_LIMIT_EXCEEDED: LiteralCommandErrorType =
    LiteralCommandErrorType::new("Maximum number of nested function calls reached");

static ERROR_COMMAND_CHAIN_LIMIT_EXCEEDED: LiteralCommandErrorType =
    LiteralCommandErrorType::new("Maximum number of commands in a function chain reached");

struct FunctionSuggestionProvider;

impl SuggestionProvider for FunctionSuggestionProvider {
    fn suggest(
        &self,
        context: &CommandContext,
        mut builder: SuggestionsBuilder,
    ) -> SuggestionProviderResult {
        let server = context.server();
        let function_names = server.datapack_manager.get_function_names();
        for name in function_names {
            builder = builder.suggest(name);
        }
        builder.build()
    }
}

/// Vanilla's `TagType.getName`.
const fn tag_type_name(tag: &NbtTag) -> &'static str {
    match tag {
        NbtTag::End => "END",
        NbtTag::Byte(_) => "BYTE",
        NbtTag::Short(_) => "SHORT",
        NbtTag::Int(_) => "INT",
        NbtTag::Long(_) => "LONG",
        NbtTag::Float(_) => "FLOAT",
        NbtTag::Double(_) => "DOUBLE",
        NbtTag::ByteArray(_) => "BYTE[]",
        NbtTag::String(_) => "STRING",
        NbtTag::List(_) => "LIST",
        NbtTag::Compound(_) => "COMPOUND",
        NbtTag::IntArray(_) => "INT[]",
        NbtTag::LongArray(_) => "LONG[]",
    }
}

/// Where the arguments for the macros of a function come from.
#[derive(Clone, Copy)]
enum FunctionArguments {
    None,
    Inline,
    Source { kind: TargetKind, has_path: bool },
}

impl FunctionArguments {
    fn get(self, context: &CommandContext) -> Result<Option<NbtCompound>, CommandSyntaxError> {
        match self {
            Self::None => Ok(None),
            Self::Inline => {
                NbtCompoundArgumentType::get(context, "arguments").map(|tag| Some(tag.clone()))
            }
            Self::Source { kind, has_path } => {
                let accessor = kind.access(context, "source")?;
                if !has_path {
                    return accessor.get_data().map(Some);
                }
                let path = NbtPathArgumentType::get(context, "path")?;
                match get_single_tag(path, accessor.as_ref())? {
                    NbtTag::Compound(compound) => Ok(Some(compound)),
                    other => Err(ERROR_ARGUMENT_NOT_COMPOUND
                        .create_without_context(TextComponent::text(tag_type_name(&other)))),
                }
            }
        }
    }
}

fn function_error(name: &str, error: FunctionRunError) -> CommandSyntaxError {
    match error {
        FunctionRunError::ChainLimitExceeded => ERROR_CHAIN_LIMIT_EXCEEDED.create_without_context(),
        FunctionRunError::CommandChainLimitExceeded => {
            ERROR_COMMAND_CHAIN_LIMIT_EXCEEDED.create_without_context()
        }
        FunctionRunError::Unknown(_) => {
            ERROR_UNKNOWN_FUNCTION.create_without_context(TextComponent::text(name.to_string()))
        }
        FunctionRunError::Instantiation { function, reason } => {
            ERROR_FUNCTION_INSTANTIATION_FAILURE
                .create_without_context(TextComponent::text(function), reason)
        }
    }
}

fn scheduled_message(functions: &[ResolvedFunction]) -> TextComponent {
    let key = if functions.len() == 1 {
        translation::java::COMMANDS_FUNCTION_SCHEDULED_SINGLE
    } else {
        translation::java::COMMANDS_FUNCTION_SCHEDULED_MULTIPLE
    };
    let ids = functions
        .iter()
        .map(|(id, _)| TextComponent::text(id.clone()))
        .collect();
    TextComponent::translate_cross(key, key, [TextComponent::join_with_comma(ids)])
}

fn result_message(function: &str, returned: ReturnValue) -> TextComponent {
    TextComponent::translate_cross(
        translation::java::COMMANDS_FUNCTION_RESULT,
        translation::java::COMMANDS_FUNCTION_RESULT,
        [
            TextComponent::text(function.to_string()),
            TextComponent::text(returned.result_value().to_string()),
        ],
    )
}

struct FunctionExecutor(FunctionArguments);

/// One run of the command, on the heap because functions nest inside it.
struct FunctionRun {
    functions: Vec<ResolvedFunction>,
    arguments: Option<NbtCompound>,
    source: CommandSource,
    _chain: FunctionChainGuard,
}

impl FunctionExecutor {
    fn prepare(&self, context: &CommandContext) -> Result<Box<FunctionRun>, CommandSyntaxError> {
        let name = FunctionArgumentType::get(context, "name")?;
        let functions = context
            .server()
            .datapack_manager
            .resolve_functions(name)
            .map_err(|error| function_error(name, error))?;
        if functions.is_empty() {
            return Err(
                ERROR_NO_FUNCTIONS.create_without_context(TextComponent::text(
                    name.trim_start_matches('#').to_string(),
                )),
            );
        }
        let arguments = self.0.get(context)?;
        let chain = FunctionChainGuard::enter().map_err(|error| function_error(name, error))?;

        context
            .source
            .send_feedback(scheduled_message(&functions), true);
        Ok(Box::new(FunctionRun {
            functions,
            arguments,
            source: DatapackManager::function_source(&context.source),
            _chain: chain,
        }))
    }
}

impl FunctionRun {
    fn run(&self, context: &CommandContext) -> Result<Option<ReturnValue>, CommandSyntaxError> {
        // `return run function` ends with the first result, otherwise a tag adds them up.
        let takes_first = self.functions.len() == 1 || is_returning_from_function();
        let mut result: Option<ReturnValue> = None;
        for function in &self.functions {
            let Some(returned) = self.call(context, function)? else {
                continue;
            };
            send_result(&context.source, &function.0, returned);
            if takes_first {
                return Ok(Some(returned));
            }
            let sum = result.map_or(0, ReturnValue::result_value);
            result = Some(ReturnValue::Success(
                sum.wrapping_add(returned.result_value()),
            ));
        }
        Ok(result)
    }

    /// Runs one function and returns its result, if it has one.
    fn call(
        &self,
        context: &CommandContext,
        function: &ResolvedFunction,
    ) -> Result<Option<ReturnValue>, CommandSyntaxError> {
        let server = context.server();
        match server.datapack_manager.call_function(
            server,
            &self.source,
            function,
            self.arguments.as_ref(),
        ) {
            Ok(call) => Ok(call.result),
            Err(error) => {
                let name = FunctionArgumentType::get(context, "name")?;
                Err(function_error(name, error))
            }
        }
    }
}

fn send_result(source: &CommandSource, function: &str, returned: ReturnValue) {
    source.send_feedback(result_message(function, returned), true);
}

impl CommandExecutor for FunctionExecutor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        let run = self.prepare(context)?;
        let Some(result) = run.run(context)? else {
            return Ok(0);
        };
        context.source.call_result(result)?;
        Ok(result.result_value())
    }

    /// A function that ends without `return` has no result.
    fn reports_result(&self) -> bool {
        false
    }
}

fn with_sources() -> LiteralArgumentBuilder {
    let mut with = literal("with");
    for (kind, name) in [
        (TargetKind::Entity, "entity"),
        (TargetKind::Block, "block"),
        (TargetKind::Storage, "storage"),
    ] {
        let executor = |has_path| FunctionExecutor(FunctionArguments::Source { kind, has_path });
        with = with.then(
            literal(name).then(
                make_target_arg(kind, "source")
                    .executes(executor(false))
                    .then(argument("path", NbtPathArgumentType).executes(executor(true))),
            ),
        );
    }
    with
}

pub fn register(dispatcher: &mut CommandDispatcher, registry: &PermissionRegistry) {
    registry.register_permission_or_panic(Permission::new(
        PERMISSION,
        DESCRIPTION,
        PermissionDefault::Op(PermissionLvl::Two),
    ));

    dispatcher.register(
        command("function", DESCRIPTION).requires(PERMISSION).then(
            argument("name", FunctionArgumentType)
                .suggests(FunctionSuggestionProvider)
                .executes(FunctionExecutor(FunctionArguments::None))
                .then(
                    argument("arguments", NbtCompoundArgumentType)
                        .executes(FunctionExecutor(FunctionArguments::Inline)),
                )
                .then(with_sources()),
        ),
    );
}
