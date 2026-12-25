use std::sync::Arc;

use puffkin_command::source::CommandSource as _;
use puffkin_util::PermissionLvl;
use puffkin_util::permission::{Permission, PermissionDefault, PermissionRegistry};

use puffkin_core::command::argument_builder::{ArgumentBuilder, argument, command, literal};
use puffkin_core::command::argument_types::core::integer::IntegerArgumentType;
use puffkin_core::command::context::command_context::CommandContext;
use puffkin_core::command::context::command_source::{
    ResultValueTaker, ReturnValue, ReturnValueCallable, ReturnValueCallback,
};
use puffkin_core::command::errors::command_syntax_error::CommandSyntaxError;
use puffkin_core::command::node::dispatcher::CommandDispatcher;
use puffkin_core::command::node::{
    CommandExecutor, CommandExecutorResult, RedirectModifier, Redirection,
};
use puffkin_core::data::datapack::{discard_function_frame, return_from_function};

const DESCRIPTION: &str = "Controls execution flow in functions and sets return values.";
const PERMISSION: &str = "minecraft:command.return";

struct ReturnValueExecutor;

impl CommandExecutor for ReturnValueExecutor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        let value = IntegerArgumentType::get(context, "value")?;
        return_from_function(ReturnValue::Success(value));
        Ok(value)
    }
}

struct ReturnFailExecutor;

impl CommandExecutor for ReturnFailExecutor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        context.source.call_result(ReturnValue::Failure)?;
        return_from_function(ReturnValue::Failure);
        Ok(0)
    }

    /// The result is a failure, but not one to show an error for.
    fn reports_result(&self) -> bool {
        false
    }
}

/// Passes the result of the command after `return run` on to the function.
struct ReturnFromFunction;

impl ReturnValueCallable for ReturnFromFunction {
    fn call(&self, value: ReturnValue) -> Result<(), CommandSyntaxError> {
        return_from_function(value);
        Ok(())
    }
}

pub fn register(dispatcher: &mut CommandDispatcher, registry: &PermissionRegistry) {
    registry.register_permission_or_panic(Permission::new(
        PERMISSION,
        DESCRIPTION,
        PermissionDefault::Op(PermissionLvl::Two),
    ));

    dispatcher.register(
        command("return", DESCRIPTION)
            .requires(PERMISSION)
            .then(argument("value", IntegerArgumentType::any()).executes(ReturnValueExecutor))
            .then(literal("fail").executes(ReturnFailExecutor))
            .then(literal("run").redirect_with_modifier(
                Redirection::Root,
                RedirectModifier::Return(Arc::new(|context: &CommandContext| {
                    discard_function_frame();
                    let callback: ReturnValueCallback = Arc::new(ReturnFromFunction);
                    let source = context.source.as_ref().clone();
                    Ok(vec![Arc::new(source.merge_command_result_taker(
                        &ResultValueTaker(vec![callback]),
                    ))])
                })),
            )),
    );
}
