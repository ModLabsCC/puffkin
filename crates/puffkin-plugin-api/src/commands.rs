//! Command and suggestion handlers
//!
//! # Building versus running
//!
//! Building a command is synchronous, since `Command::new`, `then` and `execute` are plain host
//! calls, and only the callbacks the host runs later are async: one when the command executes and
//! one when a client asks for suggestions
//!
//! `execute` and `suggest` store your handler in a table here, get an id and hand only that id to
//! the host, the same way events and tasks work
//!
//! # Where to look
//!
//! * [`Command::run`] and [`CommandNode::run`] take a closure that runs when the command executes
//! * [`CommandNode::suggest_from`] takes a closure that lists completions
//! * [`CommandNode::suggest_from_client`] leaves sounds, post effects and entities to the client,
//!   which also knows those of its resource packs
//! * [`CommandHandler`] and [`CommandSuggestionHandler`] are the traits for larger ones, which
//!   [`Command::execute`], [`CommandNode::execute`] and [`CommandNode::suggest`] attach

use std::sync::Arc;

use crate::{
    Server,
    host::command::{
        Command, CommandError, CommandNode, CommandSender, CommandSuggestion, CommandSuggestions,
        ConsumedArgs, SuggestionRequest,
    },
    registry::{LocalBoxFuture, Registry},
    text::TextComponent,
};

static COMMAND_HANDLERS: Registry<dyn ErasedCommandHandler> = Registry::new();
static COMMAND_SUGGESTION_HANDLERS: Registry<dyn ErasedSuggestionHandler> = Registry::new();

/// Handles the execution of a registered command
///
/// Attach an implementation with [`Command::execute`] or [`CommandNode::execute`]
///
/// # Examples
///
/// A handler can ask the server a question before it answers, because permission checks are
/// async host imports:
///
/// ```rust,ignore
/// struct Ping;
///
/// impl CommandHandler for Ping {
///     async fn handle(
///         &self,
///         sender: CommandSender,
///         _server: Server,
///         _args: ConsumedArgs,
///     ) -> Result<i32, CommandError> {
///         // has_permission takes only the node now, the host resolves the server itself
///         Ok(i32::from(sender.has_permission("example.ping".to_string()).await))
///     }
/// }
/// ```
#[allow(async_fn_in_trait, reason = "guest futures are intentionally not Send")]
pub trait CommandHandler: Send + Sync + 'static {
    /// Executes the command and returns the result code the server reports
    ///
    /// The sender, server and parsed arguments are owned, so they stay valid across every await
    ///
    /// The server goes on once the handler has waited one second for something outside it, such as
    /// the answer of another service. The command then counts as 0, and the handler keeps running:
    /// it can still message the sender, who also still sees its error
    ///
    /// # Errors
    ///
    /// Return a [`CommandError`] to report a failure to the sender, for example
    /// `CommandError::CommandFailed` with the message to show
    async fn handle(
        &self,
        sender: CommandSender,
        server: Server,
        args: ConsumedArgs,
    ) -> Result<i32, CommandError>;
}

/// Handles server-side suggestions for a command argument
///
/// Attach an implementation with [`CommandNode::suggest`]
#[allow(async_fn_in_trait, reason = "guest futures are intentionally not Send")]
pub trait CommandSuggestionHandler: Send + Sync + 'static {
    /// Computes the suggestions for the current command input
    ///
    /// The client gets none if this waits longer than one second for something outside the server
    ///
    /// The returned `start` and `length` say which part of the input the suggestions replace, so a
    /// handler can narrow the range when only part of an argument should change
    async fn suggest(
        &self,
        sender: CommandSender,
        server: Server,
        request: SuggestionRequest,
    ) -> CommandSuggestions;
}

trait ErasedCommandHandler: Send + Sync {
    fn handle_erased(
        &self,
        sender: CommandSender,
        server: Server,
        args: ConsumedArgs,
    ) -> LocalBoxFuture<'_, Result<i32, CommandError>>;
}

impl<H: CommandHandler> ErasedCommandHandler for H {
    fn handle_erased(
        &self,
        sender: CommandSender,
        server: Server,
        args: ConsumedArgs,
    ) -> LocalBoxFuture<'_, Result<i32, CommandError>> {
        Box::pin(self.handle(sender, server, args))
    }
}

trait ErasedSuggestionHandler: Send + Sync {
    fn suggest_erased(
        &self,
        sender: CommandSender,
        server: Server,
        request: SuggestionRequest,
    ) -> LocalBoxFuture<'_, CommandSuggestions>;
}

impl<H: CommandSuggestionHandler> ErasedSuggestionHandler for H {
    fn suggest_erased(
        &self,
        sender: CommandSender,
        server: Server,
        request: SuggestionRequest,
    ) -> LocalBoxFuture<'_, CommandSuggestions> {
        Box::pin(self.suggest(sender, server, request))
    }
}

struct RunClosure<F>(F);

impl<F> CommandHandler for RunClosure<F>
where
    F: AsyncFn(CommandSender, Server, ConsumedArgs) -> Result<i32, CommandError>
        + Send
        + Sync
        + 'static,
{
    async fn handle(
        &self,
        sender: CommandSender,
        server: Server,
        args: ConsumedArgs,
    ) -> Result<i32, CommandError> {
        (self.0)(sender, server, args).await
    }
}

struct SuggestClosure<F>(F);

impl<F, V> CommandSuggestionHandler for SuggestClosure<F>
where
    F: AsyncFn(CommandSender, Server, SuggestionRequest) -> V + Send + Sync + 'static,
    V: IntoIterator<Item: Into<String>>,
{
    async fn suggest(
        &self,
        sender: CommandSender,
        server: Server,
        request: SuggestionRequest,
    ) -> CommandSuggestions {
        let start = request.start;
        let typed = request.remaining.clone();
        let values = (self.0)(sender, server, request).await;
        CommandSuggestions {
            start,
            length: typed.len() as u32,
            values: values
                .into_iter()
                .map(Into::into)
                .filter(|value: &String| starts_with_ignore_case(value, &typed))
                .map(|value| CommandSuggestion {
                    value,
                    tooltip: None,
                })
                .collect(),
        }
    }
}

fn starts_with_ignore_case(value: &str, typed: &str) -> bool {
    value.to_lowercase().starts_with(&typed.to_lowercase())
}

/// Fails the command with this message
impl From<&str> for CommandError {
    fn from(message: &str) -> Self {
        Self::CommandFailed(TextComponent::text(message))
    }
}

/// Fails the command with this message
impl From<String> for CommandError {
    fn from(message: String) -> Self {
        message.as_str().into()
    }
}

/// Fails the command with this message
impl From<TextComponent> for CommandError {
    fn from(message: TextComponent) -> Self {
        Self::CommandFailed(message)
    }
}

// A command id with no handler is a plugin bug, but trapping would take the whole plugin down, so
// the sender gets a failure message instead
pub(crate) async fn dispatch_command(
    command_id: u32,
    sender: CommandSender,
    server: Server,
    args: ConsumedArgs,
) -> Result<i32, CommandError> {
    // The registry lock is released before the handler runs
    let Some(handler) = COMMAND_HANDLERS.get(command_id) else {
        return Err(CommandError::CommandFailed(TextComponent::text(&format!(
            "this command has no handler (id {command_id}), which is a bug in the plugin"
        ))));
    };
    handler.handle_erased(sender, server, args).await
}

// An unknown suggestion id answers with an empty list for the same reason
pub(crate) async fn dispatch_suggestion(
    handler_id: u32,
    sender: CommandSender,
    server: Server,
    request: SuggestionRequest,
) -> CommandSuggestions {
    let Some(handler) = COMMAND_SUGGESTION_HANDLERS.get(handler_id) else {
        return CommandSuggestions {
            start: request.start,
            length: 0,
            values: Vec::new(),
        };
    };
    handler.suggest_erased(sender, server, request).await
}

impl Command {
    /// Attaches an execution handler to this command and returns the command for chaining
    ///
    /// The handler is stored here and the host is given only its id, through
    /// `execute-with-handler-id`
    ///
    /// # Examples
    ///
    /// ```rust,ignore
    /// let ping = Command::new(&["ping".to_string()], "replies when allowed").execute(Ping);
    /// context.register_command(ping, "example.ping".to_string()).await;
    /// ```
    #[must_use]
    pub fn execute<H: CommandHandler>(self, handler: H) -> Self {
        let id = COMMAND_HANDLERS.register(Arc::new(handler));
        self.execute_with_handler_id(id)
    }

    /// Runs a closure when this command executes and returns the command for chaining
    ///
    /// The number it returns is the result of the command, and a text as the error is shown to the
    /// sender. [`CommandHandler::handle`] says how long the server waits
    ///
    /// # Examples
    ///
    /// ```rust,ignore
    /// let heal = Command::new(&["heal".into()], "Heals you").run(async |sender, _server, _args| {
    ///     let player = sender.as_player().ok_or("Only players can be healed.")?;
    ///     player.set_health(20.0);
    ///     Ok(1)
    /// });
    /// context.register_command(heal, "example:heal".into()).await;
    /// ```
    #[must_use]
    pub fn run<F>(self, handler: F) -> Self
    where
        F: AsyncFn(CommandSender, Server, ConsumedArgs) -> Result<i32, CommandError>
            + Send
            + Sync
            + 'static,
    {
        self.execute(RunClosure(handler))
    }
}

impl CommandNode {
    /// Attaches an execution handler to this node and returns the node for chaining
    ///
    /// The handler runs when this node is the last one matched during dispatch, which makes it
    /// the way to give a subcommand or an argument branch its own behaviour
    #[must_use]
    pub fn execute<H: CommandHandler>(self, handler: H) -> Self {
        let id = COMMAND_HANDLERS.register(Arc::new(handler));
        self.execute_with_handler_id(id)
    }

    /// Runs a closure when this node is the last one matched, as [`Command::run`] does
    #[must_use]
    pub fn run<F>(self, handler: F) -> Self
    where
        F: AsyncFn(CommandSender, Server, ConsumedArgs) -> Result<i32, CommandError>
            + Send
            + Sync
            + 'static,
    {
        self.execute(RunClosure(handler))
    }

    /// Suggests what the closure lists for this argument, and returns the node for chaining
    ///
    /// The closure lists everything that makes sense, and the client gets what starts with what
    /// the player has typed so far. Upper and lower case count as the same
    ///
    /// For tooltips, or to replace only a part of the argument, use [`suggest`](Self::suggest)
    ///
    /// # Examples
    ///
    /// ```rust,ignore
    /// let color = CommandNode::argument("color", &ArgumentType::String(StringType::SingleWord))
    ///     .suggest_from(async |_sender, _server, _request| ["gold", "green", "red"]);
    /// ```
    #[must_use]
    pub fn suggest_from<F, V>(self, values: F) -> Self
    where
        F: AsyncFn(CommandSender, Server, SuggestionRequest) -> V + Send + Sync + 'static,
        V: IntoIterator<Item: Into<String>> + 'static,
    {
        self.suggest(SuggestClosure(values))
    }

    /// Attaches a server-side suggestion handler to this argument node and returns the node
    ///
    /// Java clients are told to ask the server for completions with `minecraft:ask_server`, and
    /// the handler runs each time a client does
    #[must_use]
    pub fn suggest<H: CommandSuggestionHandler>(self, handler: H) -> Self {
        let id = COMMAND_SUGGESTION_HANDLERS.register(Arc::new(handler));
        self.suggest_with_handler_id(id)
    }
}
