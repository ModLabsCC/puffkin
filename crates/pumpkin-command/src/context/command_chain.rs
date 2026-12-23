use std::cell::RefCell;
use std::marker::PhantomData;

use pumpkin_data::translation::java::COMMAND_FORKLIMIT;
use pumpkin_util::text::TextComponent;
use tracing::info;

use crate::errors::command_syntax_error::CommandSyntaxError;
use crate::errors::error_types::{CommandErrorType, LiteralCommandErrorType};
use crate::source::CommandSource;

pub static ERROR_FORK_LIMIT_REACHED: CommandErrorType<1> =
    CommandErrorType::new(COMMAND_FORKLIMIT, COMMAND_FORKLIMIT);

pub static ERROR_COMMAND_LIMIT_REACHED: LiteralCommandErrorType =
    LiteralCommandErrorType::new("Maximum number of commands in a command chain reached");

pub static ERROR_SUMMON_LIMIT_REACHED: LiteralCommandErrorType =
    LiteralCommandErrorType::new("Too many entities to summon with one command");

/// What one top-level command may do, together with every command and function it runs.
#[derive(Clone, Copy, Debug)]
pub struct CommandLimits {
    /// Vanilla's `max_command_sequence_length` game rule.
    pub commands: usize,
    /// Vanilla's `max_command_forks` game rule.
    pub forks: usize,
    /// How many entities may be summoned. Vanilla has no such limit.
    pub summons: usize,
}

impl Default for CommandLimits {
    fn default() -> Self {
        Self {
            commands: 65536,
            forks: 65536,
            summons: usize::MAX,
        }
    }
}

struct ChainState {
    limits: CommandLimits,
    commands: usize,
    summons: usize,
    /// The limit that ended this chain. Nothing in it runs anymore.
    stopped: Option<CommandSyntaxError>,
}

impl ChainState {
    fn stop(&mut self, error: CommandSyntaxError) -> CommandSyntaxError {
        info!(
            "Command execution stopped due to limit: {}",
            error.message.clone().get_text()
        );
        self.stopped.insert(error).clone()
    }
}

thread_local! {
    static CHAIN: RefCell<Option<ChainState>> = const { RefCell::new(None) };
}

/// The commands caused by one top-level command, vanilla's `ExecutionContext`.
///
/// Commands run on one thread from start to end, so nested ones join the chain of that thread.
#[must_use = "the chain ends when this is dropped"]
pub struct CommandChain {
    outermost: bool,
    not_send: PhantomData<*const ()>,
}

impl CommandChain {
    /// Joins the running chain, or starts one with the limits of `source`.
    pub fn enter(source: &impl CommandSource) -> Self {
        let outermost = CHAIN.with_borrow(Option::is_none);
        if outermost {
            let limits = source.command_limits();
            CHAIN.set(Some(ChainState {
                limits,
                commands: 0,
                summons: 0,
                stopped: None,
            }));
        }
        Self {
            outermost,
            not_send: PhantomData,
        }
    }

    /// The error of the limit that stopped the running chain.
    #[must_use]
    pub fn stopped() -> Option<CommandSyntaxError> {
        CHAIN.with_borrow(|chain| chain.as_ref()?.stopped.clone())
    }

    /// Counts one command or redirect, vanilla's `ExecutionContext.incrementCost`.
    pub(crate) fn count_command() -> Result<(), CommandSyntaxError> {
        Self::update(|chain| {
            if chain.commands >= chain.limits.commands {
                return Err(chain.stop(ERROR_COMMAND_LIMIT_REACHED.create_without_context()));
            }
            chain.commands += 1;
            Ok(())
        })
    }

    /// Checks how many sources a redirect of the current command leads to.
    pub(crate) fn check_forks(count: usize) -> Result<(), CommandSyntaxError> {
        Self::update(|chain| {
            // Vanilla already refuses to reach the limit.
            if count >= chain.limits.forks {
                return Err(ERROR_FORK_LIMIT_REACHED
                    .create_without_context(TextComponent::text(chain.limits.forks.to_string())));
            }
            Ok(())
        })
    }

    /// Reserves `count` summoned entities, or none of them if they are too many.
    pub(crate) fn reserve_summons(count: usize) -> Result<(), CommandSyntaxError> {
        Self::update(|chain| {
            let summons = chain.summons + count;
            let maximum = chain.limits.summons;
            if summons > maximum {
                return Err(chain.stop(CommandSyntaxError::create_without_context(
                    &ERROR_SUMMON_LIMIT_REACHED,
                    TextComponent::text(format!(
                        "{} (maximum {maximum}, specified {summons})",
                        ERROR_SUMMON_LIMIT_REACHED.literal
                    )),
                )));
            }
            chain.summons = summons;
            Ok(())
        })
    }

    fn update(
        update: impl FnOnce(&mut ChainState) -> Result<(), CommandSyntaxError>,
    ) -> Result<(), CommandSyntaxError> {
        CHAIN.with_borrow_mut(|chain| {
            let Some(chain) = chain else {
                return Ok(());
            };
            chain.stopped.clone().map_or(Ok(()), Err)?;
            update(chain)
        })
    }
}

impl Drop for CommandChain {
    fn drop(&mut self) {
        if self.outermost {
            CHAIN.set(None);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::argument_builder::{ArgumentBuilder, command};
    use crate::context::command_context::CommandContext;
    use crate::node::dispatcher::CommandDispatcher;
    use crate::node::{CommandExecutor, CommandExecutorResult, RedirectModifier, Redirection};

    #[derive(Clone)]
    struct LimitedSource(CommandLimits);

    impl CommandSource for LimitedSource {
        fn send_message(&self, _message: TextComponent) {}

        fn command_limits(&self) -> CommandLimits {
            self.0
        }
    }

    struct CountRuns {
        runs: Arc<AtomicUsize>,
        summons: bool,
    }

    impl CommandExecutor<LimitedSource> for CountRuns {
        fn execute(&self, _context: &CommandContext<LimitedSource>) -> CommandExecutorResult {
            self.runs.fetch_add(1, Ordering::Relaxed);
            Ok(1)
        }

        fn summons_entity(&self) -> bool {
            self.summons
        }
    }

    /// `run`, `summon` and the redirect `with` count their runs. `with` and `summon` add entities,
    /// `twice` runs the rest for two sources.
    fn dispatcher() -> (CommandDispatcher<LimitedSource>, Arc<AtomicUsize>) {
        let runs = Arc::new(AtomicUsize::new(0));
        let mut dispatcher = CommandDispatcher::new();
        for (name, summons) in [("run", false), ("summon", true)] {
            let runs = runs.clone();
            dispatcher.register(command(name, "").executes(CountRuns { runs, summons }));
        }
        dispatcher.register(command("twice", "").fork(
            Redirection::Root,
            RedirectModifier::Custom(Arc::new(|context: &CommandContext<LimitedSource>| {
                Ok(vec![context.source.clone(); 2])
            })),
        ));
        let summons = runs.clone();
        dispatcher.register(command("with", "").redirect_with_modifier(
            Redirection::Root,
            RedirectModifier::Summon(Arc::new(move |context: &CommandContext<LimitedSource>| {
                summons.fetch_add(1, Ordering::Relaxed);
                Ok(vec![context.source.clone()])
            })),
        ));
        (dispatcher, runs)
    }

    #[test]
    fn forks_must_stay_below_the_limit() {
        let (dispatcher, runs) = dispatcher();
        let source = LimitedSource(CommandLimits {
            forks: 4,
            ..CommandLimits::default()
        });

        assert_eq!(dispatcher.execute_input("twice run", &source), Ok(2));
        let error = dispatcher
            .execute_input("twice twice run", &source)
            .expect_err("vanilla refuses to reach the limit");
        assert_eq!(error.error_type, &ERROR_FORK_LIMIT_REACHED);
        assert_eq!(runs.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn nested_commands_share_one_budget() {
        let (dispatcher, runs) = dispatcher();
        let source = LimitedSource(CommandLimits {
            commands: 4,
            ..CommandLimits::default()
        });

        let chain = CommandChain::enter(&source);
        // The redirect counts too.
        assert_eq!(dispatcher.execute_input("twice run", &source), Ok(2));
        let error = dispatcher
            .execute_input("twice run", &source)
            .expect_err("only the redirect fits");
        assert_eq!(error.error_type, &ERROR_COMMAND_LIMIT_REACHED);
        assert_eq!(CommandChain::stopped(), Some(error));
        assert_eq!(runs.load(Ordering::Relaxed), 2);

        drop(chain);
        assert_eq!(dispatcher.execute_input("twice run", &source), Ok(2));
    }

    #[test]
    fn too_many_summons_are_refused_before_the_first_one() {
        let (dispatcher, runs) = dispatcher();
        let source = LimitedSource(CommandLimits {
            summons: 3,
            ..CommandLimits::default()
        });

        assert_eq!(dispatcher.execute_input("twice twice run", &source), Ok(4));
        for flood in ["twice twice summon", "twice twice with run"] {
            assert!(dispatcher.execute_input(flood, &source).is_err());
        }
        assert_eq!(runs.load(Ordering::Relaxed), 4);

        let _chain = CommandChain::enter(&source);
        assert_eq!(dispatcher.execute_input("twice summon", &source), Ok(2));
        assert!(dispatcher.execute_input("twice summon", &source).is_err());
        assert_eq!(runs.load(Ordering::Relaxed), 6);
    }
}
