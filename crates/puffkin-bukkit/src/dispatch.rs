//! Runs command lines for plugins.

use std::cell::Cell;

use puffkin_core::command::{CommandDispatcher, CommandSender, CommandSource};
use puffkin_nbt::compound::NbtCompound;
use soulshale_abi::{
    Str, Uuid, WorldHandle,
    commands::{CommandResult, Sender, ServerCommand, sender},
    status,
};
use soulshale_plugin_host::api::{self, Caller, Error, Result};

use crate::{convert, main_thread, server::GameServer, world::WorldView};

/// How deep commands may run commands.
const MAX_DEPTH: u32 = 16;

thread_local! {
    /// The commands running now, on the plugin thread.
    static DEPTH: Cell<u32> = const { Cell::new(0) };
}

struct Running;

impl Running {
    fn start() -> Result<Self> {
        if DEPTH.get() >= MAX_DEPTH {
            return Err(Error::new(
                status::ERROR,
                "commands run each other too deep",
            ));
        }
        DEPTH.set(DEPTH.get() + 1);
        Ok(Self)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        DEPTH.set(DEPTH.get() - 1);
    }
}

/// Runs `line`, which must not be on the plugin thread: it may be a plugin's command.
fn execute(dispatcher: &CommandDispatcher, source: &CommandSource, line: &str) -> CommandResult {
    let mut result = CommandResult {
        known: false.into(),
        parsed: false.into(),
        successes: 0,
        result: 0,
    };
    let parsed = dispatcher.parse_input(line, source);
    result.known = (!parsed.context.range.is_empty()).into();
    result.parsed = parsed.reader.peek().is_none().into();
    match dispatcher.execute_input(line, source) {
        Ok(value) => (result.successes, result.result) = (1, value),
        Err(error) => CommandDispatcher::send_error_to_source(source, error, line),
    }
    result
}

impl WorldView {
    fn source(&self, by: &Sender) -> Result<CommandSource> {
        let server = &self.game.server;
        let console = || {
            CommandSender::Console
                .into_source(server)
                .with_world(self.world.clone())
        };
        Ok(match by.kind {
            sender::CONSOLE => console(),
            sender::PLAYER => CommandSender::Player(self.player(by.entity)?).into_source(server),
            sender::ENTITY => {
                let entity = self.entity(by.entity)?;
                let position = entity.get_entity().pos.load();
                console()
                    .with_entity(entity)
                    .with_position(position)
                    .with_silent()
            }
            sender::COMMAND_BLOCK => console().with_position(convert::vector(by.pos)),
            _ => return Err(Error::invalid("no such sender")),
        })
    }
}

impl api::CommandsWrite for WorldView {
    fn run(&mut self, _: WorldHandle, sender: &Sender, line: &str) -> Result<CommandResult> {
        let _running = Running::start()?;
        let source = self.source(sender)?;
        let line = line.to_owned();
        let dispatcher = self.game.server.command_dispatcher.load_full();
        let run = move || execute(&dispatcher, &source, &line);
        main_thread::wait(self.game.server.runtime.spawn_blocking(run))
            .map_err(|_| Error::new(status::ERROR, "the command failed"))
    }
}

impl GameServer {
    fn storage(&self) -> std::sync::MutexGuard<'_, std::collections::HashMap<String, NbtCompound>> {
        self.server
            .command_storage
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl api::CommandsGlobal for GameServer {
    fn run_console(&self, _: &Caller<'_>, line: &str) -> Result<()> {
        let source = CommandSender::Console.into_source(&self.server);
        let line = line.strip_prefix('/').unwrap_or(line).to_owned();
        let server = self.server.clone();
        self.server.runtime.spawn_blocking(move || {
            server
                .command_dispatcher
                .load()
                .handle_command(&source, &line);
        });
        Ok(())
    }

    fn update(&self, _: &Caller<'_>, player: Uuid) -> Result<()> {
        let player = self.player(player)?;
        puffkin_core::command::client_suggestions::send_c_commands_packet(
            &player,
            &self.server,
            &self.server.command_dispatcher.load(),
        );
        Ok(())
    }

    fn server_commands(&self, _: &Caller<'_>, out: &mut dyn FnMut(&ServerCommand)) -> Result<()> {
        for name in self
            .server
            .command_dispatcher
            .load()
            .get_all_commands()
            .keys()
        {
            out(&ServerCommand {
                size: convert::size_of::<ServerCommand>(),
                name: Str::new(name),
                permission: Str::new(""),
                level: 0,
                alias: false.into(),
            });
        }
        Ok(())
    }

    fn storage(&self, _: &Caller<'_>, id: &str) -> Result<Vec<u8>> {
        let nbt = Self::storage(self).get(&*convert::qualified(id)).cloned();
        Ok(convert::nbt_bytes(nbt.unwrap_or_default()))
    }

    fn set_storage(&self, _: &Caller<'_>, id: &str, nbt: &[u8]) -> Result<()> {
        let (id, nbt) = (convert::qualified(id).into_owned(), convert::nbt(nbt)?);
        if nbt.is_empty() {
            Self::storage(self).remove(&id);
        } else {
            Self::storage(self).insert(id, nbt);
        }
        Ok(())
    }

    fn storage_keys(&self, _: &Caller<'_>, out: &mut dyn FnMut(&Str)) -> Result<()> {
        let keys: Vec<String> = Self::storage(self).keys().cloned().collect();
        for key in &keys {
            out(&Str::new(key));
        }
        Ok(())
    }
}
