use std::sync::Arc;

use puffkin_util::text::{
    TextComponent,
    color::{Color, NamedColor},
};

use crate::puffkin::plugin::command::{CommandError as CommandErrorWit, SuggestionRequest};
use crate::{
    args::build_consumed_args_from_context,
    block_on_callback,
    plugin::{Callback, WasmPlugin},
    state::PluginHostState,
};
use puffkin_core::{
    command::{
        context::{command_context::CommandContext, string_range::StringRange},
        errors::error_types::DISPATCHER_PARSE_EXCEPTION,
        node::{CommandExecutor, CommandExecutorResult, dispatcher::CommandDispatcher},
        suggestion::{
            Suggestion,
            provider::SuggestionProvider,
            suggestions::{Suggestions, SuggestionsBuilder},
        },
    },
    server::Server,
};
use puffkin_plugin_runtime::failure_reason;

fn map_command_result(
    state: &mut PluginHostState,
    result: Result<i32, CommandErrorWit>,
) -> CommandExecutorResult {
    match result {
        Ok(value) => Ok(value),
        Err(CommandErrorWit::InvalidConsumption(value)) => Err(DISPATCHER_PARSE_EXCEPTION
            .create_without_context(TextComponent::text(format!(
                "Invalid consumption: {value:?}"
            )))),
        Err(CommandErrorWit::InvalidRequirement) => Err(DISPATCHER_PARSE_EXCEPTION
            .create_without_context(TextComponent::text("Invalid requirement"))),
        Err(CommandErrorWit::PermissionDenied) => Err(DISPATCHER_PARSE_EXCEPTION
            .create_without_context(TextComponent::text("Permission denied"))),
        Err(CommandErrorWit::CommandFailed(resource)) => Err(DISPATCHER_PARSE_EXCEPTION
            .create_without_context(
                state
                    .take(resource)
                    .expect("todo: make this method return a result"),
            )),
    }
}

fn command_result(result: wasmtime::Result<CommandExecutorResult>) -> CommandExecutorResult {
    result.map_err(|error| {
        DISPATCHER_PARSE_EXCEPTION.create_without_context(
            TextComponent::text(format!(
                "Wasm command failed with following error: {}",
                failure_reason(&error)
            ))
            .color(Color::Named(NamedColor::Red)),
        )
    })?
}

pub struct WasmCommandExecutor {
    pub handler_id: u32,
    pub plugin: Arc<WasmPlugin>,
    pub server: Arc<Server>,
}

impl CommandExecutor for WasmCommandExecutor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        let sender = context.source.output.clone();
        let server = self.server.clone();
        let consumed_args = build_consumed_args_from_context(context);
        let handler_id = self.handler_id;
        let plugin = Arc::clone(&self.plugin);

        block_on_callback(&self.server.runtime, async {
            let started = self
                .plugin
                .store
                .start_guest_call(None, move |mut guest| {
                    Box::pin(async move {
                        let (sender_resource, server_resource, args_resource) =
                            guest.with(|mut store| {
                                let sender_resource = store.data_mut().add(sender)?;
                                let server_resource = match store.data_mut().add(server) {
                                    Ok(resource) => resource,
                                    Err(error) => {
                                        store.data_mut().discard(sender_resource);
                                        return Err(error);
                                    }
                                };
                                let args_resource = match store.data_mut().add(consumed_args) {
                                    Ok(resource) => resource,
                                    Err(error) => {
                                        store.data_mut().discard(sender_resource);
                                        store.data_mut().discard(server_resource);
                                        return Err(error);
                                    }
                                };
                                Ok::<_, wasmtime::Error>((
                                    sender_resource,
                                    server_resource,
                                    args_resource,
                                ))
                            })?;

                        let result = plugin
                            .instance::<crate::Plugin>()
                            .call_handle_command(
                                &mut guest,
                                handler_id,
                                sender_resource,
                                server_resource,
                                args_resource,
                            )
                            .await;

                        guest.with(|mut store| {
                            result.map(|result| map_command_result(store.data_mut(), result))
                        })
                    })
                })
                .await;
            let input = context.input.clone();
            let plugin = Arc::clone(&self.plugin);
            let finish = move |result: wasmtime::Result<CommandExecutorResult>| {
                if let Err(error) = &result {
                    let name = input.split(' ').next().unwrap_or_default();
                    plugin.log_failure(format_args!("the command /{name}"), error);
                }
                command_result(result)
            };
            let call = match started {
                Ok(call) => call,
                Err(error) => return finish(Err(error)),
            };
            let source = Arc::clone(&context.source);
            let input = context.input.clone();
            let finish_late = finish.clone();
            let report_late = move |result| {
                if let Err(error) = finish_late(result) {
                    CommandDispatcher::send_error_to_source(&*source, error, &input);
                }
            };
            self.plugin
                .finish_in_time(Callback::Command(handler_id), call, report_late)
                .await
                .map_or(Ok(0), finish)
        })
    }
}

/// The part of `input` that the suggestions of a plugin replace.
///
/// That is the whole argument, unless the plugin names a part of it. Nothing is a part of it only
/// at the end, where the player types.
fn replaced_range(input: &str, argument: usize, start: u32, length: u32) -> StringRange {
    let start = start as usize;
    let end = start.saturating_add(length as usize);
    let is_part =
        start >= argument && input.get(start..end).is_some() && (start < end || end == input.len());
    if is_part {
        StringRange::between(start, end)
    } else {
        StringRange::between(argument.min(input.len()), input.len())
    }
}

pub struct WasmCommandSuggestionProvider {
    pub handler_id: u32,
    pub plugin: Arc<WasmPlugin>,
    pub server: Arc<Server>,
}

impl SuggestionProvider for WasmCommandSuggestionProvider {
    fn suggest(&self, context: &CommandContext, builder: SuggestionsBuilder) -> Suggestions {
        let sender = context.source.output.clone();
        let server = self.server.clone();
        let input = context.input.clone();
        let request = SuggestionRequest {
            input: input.clone(),
            cursor: input.len().try_into().unwrap_or(u32::MAX),
            start: builder.start.try_into().unwrap_or(u32::MAX),
            remaining: builder.remaining().to_string(),
        };
        let handler_id = self.handler_id;
        let plugin = Arc::clone(&self.plugin);

        block_on_callback(&self.server.runtime, async {
            let started = self
                .plugin
                .store
                .start_guest_call(None, move |mut guest| {
                    Box::pin(async move {
                        let (sender_resource, server_resource) = guest.with(|mut store| {
                            let sender_resource = store.data_mut().add(sender)?;
                            let server_resource = match store.data_mut().add(server) {
                                Ok(resource) => resource,
                                Err(error) => {
                                    store.data_mut().discard(sender_resource);
                                    return Err(error);
                                }
                            };
                            Ok::<_, wasmtime::Error>((sender_resource, server_resource))
                        })?;
                        let response = plugin
                            .instance::<crate::Plugin>()
                            .call_handle_command_suggestion(
                                &mut guest,
                                handler_id,
                                sender_resource,
                                server_resource,
                                request,
                            )
                            .await;
                        guest.with(|mut store| {
                            response.map(|response| {
                                let mut builder = builder;
                                let range = replaced_range(
                                    &builder.input,
                                    builder.start,
                                    response.start,
                                    response.length,
                                );
                                for suggestion in response.values {
                                    let tooltip = suggestion.tooltip.map(|tooltip| {
                                        store
                                            .data_mut()
                                            .take(tooltip)
                                            .expect("Invalid text component")
                                    });
                                    if suggestion.value != range.substring_slice(&builder.input) {
                                        builder.result.push(Suggestion::new(
                                            range,
                                            suggestion.value,
                                            tooltip,
                                        ));
                                    }
                                }
                                builder.build()
                            })
                        })
                    })
                })
                .await;
            let suggestions = |result: wasmtime::Result<Suggestions>| {
                result.unwrap_or_else(|error| {
                    tracing::error!("Wasm command suggestion failed: {error}");
                    Suggestions::empty()
                })
            };
            match started {
                Ok(call) => {
                    let callback = Callback::CommandSuggestion(handler_id);
                    let late = move |result| drop(suggestions(result));
                    self.plugin
                        .finish_in_time(callback, call, late)
                        .await
                        .map_or_else(Suggestions::empty, suggestions)
                }
                Err(error) => suggestions(Err(error)),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plugin_replaces_a_part_of_its_argument() {
        let input = "lp user Zoë per";
        let part = |start, length| replaced_range(input, 3, start, length).substring_slice(input);
        assert_eq!(part(13, 3), "per");
        assert_eq!(part(3, 13), "user Zoë per");
        assert_eq!(part(16, 0), "");

        // Outside of the argument, empty in the middle, too long or inside of a character
        for (start, length) in [(0, 2), (3, 0), (13, 4), (11, 5), (u32::MAX, u32::MAX)] {
            assert_eq!(part(start, length), "user Zoë per", "{start} {length}");
        }
    }
}
