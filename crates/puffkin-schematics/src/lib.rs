//! Shows and places files of the Litematica mod and Sponge schematics with `/schematic`.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

mod command;
mod library;
mod litematic;
mod paste;
mod placement;
mod preview;
mod schematic;
mod sponge;

use std::{
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Instant,
};

use puffkin_core::{
    command::context::command_source::CommandSource,
    plugin::{
        BoxFuture, EventPriority, EventRwHandler, player::player_leave::PlayerLeaveEvent,
        server::server_tick_start::ServerTickStartEvent,
    },
    server::Server,
};
use puffkin_util::text::TextComponent;
use rustc_hash::FxHashMap;
use uuid::Uuid;

use crate::{
    library::SchematicFile,
    paste::{Counts, Paste, Queue, Tick, Undo},
    placement::{PlacedBlocks, Placement},
    preview::Preview,
    schematic::{FileError, Schematic},
};

/// How many pastes one player can take back.
const MAX_UNDO: usize = 10;

/// What one player does, or the console.
#[derive(Default)]
struct Session {
    preview: Option<Preview>,
    undo: Vec<Undo>,
}

/// What happens with a file after it was read.
#[derive(Clone, Copy)]
enum Action {
    Preview,
    Paste,
}

struct Loaded {
    source: CommandSource,
    name: String,
    action: Action,
    /// The origin is missing if the command did not name one.
    placement: Placement,
    has_origin: bool,
    air: bool,
    result: Result<Schematic, FileError>,
}

/// Who started a paste, to tell them when it is done.
struct Task {
    source: CommandSource,
    name: String,
    started: Instant,
    is_undo: bool,
}

struct Schematics {
    sessions: Mutex<FxHashMap<Uuid, Session>>,
    /// Files that were read since the last tick.
    loaded: Mutex<Vec<Loaded>>,
    /// Pastes that were started since the last tick.
    added: Mutex<Vec<(Paste, Task)>>,
    /// Only used by the tick.
    queue: Mutex<Queue<Task>>,
}

/// Adds the command.
pub fn register(server: &Arc<Server>) {
    let schematics = Arc::new(Schematics {
        sessions: Mutex::default(),
        loaded: Mutex::default(),
        added: Mutex::default(),
        queue: Mutex::new(Queue::new()),
    });
    command::register(server, &schematics);
    let events = &server.plugin_manager;
    let priority = EventPriority::Normal;
    events.register_blocking::<PlayerLeaveEvent, _>(schematics.clone(), priority.clone(), None);
    events.register_blocking::<ServerTickStartEvent, _>(schematics, priority, None);
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The player, or nobody for the console and command blocks.
fn owner(source: &CommandSource) -> Uuid {
    source
        .as_player()
        .map_or(Uuid::nil(), |player| player.gameprofile.id)
}

impl Schematics {
    fn with_session<T>(&self, source: &CommandSource, change: impl FnOnce(&mut Session) -> T) -> T {
        change(lock(&self.sessions).entry(owner(source)).or_default())
    }

    /// Reads a file without stopping the server. The rest happens in a later tick.
    fn load(
        self: &Arc<Self>,
        source: CommandSource,
        file: SchematicFile,
        action: Action,
        placement: Placement,
        has_origin: bool,
        air: bool,
    ) {
        let schematics = self.clone();
        let runtime = source.server().runtime.clone();
        runtime.spawn_blocking(move || {
            let result = file.read();
            lock(&schematics.loaded).push(Loaded {
                source,
                name: file.name,
                action,
                placement,
                has_origin,
                air,
                result,
            });
        });
    }

    fn use_loaded(&self, mut loaded: Loaded) {
        let schematic = match loaded.result {
            Ok(schematic) => Arc::new(schematic),
            Err(error) => {
                loaded.source.send_error(TextComponent::text(format!(
                    "Failed to read {}: {error}",
                    loaded.name
                )));
                return;
            }
        };
        if !schematic.unknown_blocks.is_empty() {
            loaded.source.send_message(TextComponent::text(format!(
                "Left out blocks that this version does not have: {}",
                schematic
                    .unknown_blocks
                    .iter()
                    .map(String::as_str)
                    .collect::<Vec<_>>()
                    .join(", ")
            )));
        }
        if !loaded.has_origin {
            let size = loaded.placement.size(schematic.size);
            loaded.placement.origin = command::in_front_of(&loaded.source, size);
        }
        let blocks = PlacedBlocks::new(schematic, loaded.placement, loaded.air);
        match loaded.action {
            Action::Preview => self.show(&loaded.source, loaded.name, blocks),
            Action::Paste => self.paste(loaded.source, loaded.name, blocks),
        }
    }

    /// Replaces the preview of a player.
    fn show(&self, source: &CommandSource, name: String, blocks: PlacedBlocks) {
        let Some(player) = source.as_player() else {
            return;
        };
        let preview = Preview::new(name, player.world(), blocks);
        source.send_message(command::describe(&preview));
        let old = self.with_session(source, |session| session.preview.replace(preview));
        if let Some(old) = old {
            old.hide(&player);
        }
    }

    fn paste(&self, source: CommandSource, name: String, blocks: PlacedBlocks) {
        let paste = Paste::new(name.clone(), source.world().clone(), blocks);
        self.start(paste, source, name, false);
    }

    fn start(&self, paste: Paste, source: CommandSource, name: String, is_undo: bool) {
        let task = Task {
            source,
            name,
            started: Instant::now(),
            is_undo,
        };
        lock(&self.added).push((paste, task));
    }

    fn finish(&self, paste: Paste, task: &Task, succeeded: bool) {
        if !succeeded {
            task.source.send_error(TextComponent::text(format!(
                "Gave up on {} because its chunks do not load",
                task.name
            )));
            return;
        }
        let Counts {
            blocks,
            block_entities,
            entities,
        } = paste.counts;
        let seconds = task.started.elapsed().as_secs_f64();
        let verb = if task.is_undo { "Took back" } else { "Placed" };
        let message = TextComponent::text(format!(
            "{verb} {}: {blocks} blocks changed, {block_entities} with data, {entities} entities, {seconds:.1} s",
            task.name
        ));
        if task.is_undo {
            task.source.send_feedback(message, true);
            return;
        }
        let message = message.add_child(command::button("Undo", "/schematic undo"));
        task.source.send_feedback(message, true);
        self.with_session(&task.source, |session| {
            if session.undo.len() == MAX_UNDO {
                session.undo.remove(0);
            }
            session.undo.push(paste.undo);
        });
    }

    fn tick(&self, server: &Arc<Server>) {
        let loaded = std::mem::take(&mut *lock(&self.loaded));
        for loaded in loaded {
            self.use_loaded(loaded);
        }

        let mut queue = lock(&self.queue);
        for (paste, task) in lock(&self.added).drain(..) {
            queue.add(paste, task);
        }
        if !queue.is_empty() {
            let Tick { finished, resent } = queue.tick();
            if let Some((paste, task, succeeded)) = finished {
                self.finish(paste, &task, succeeded);
            }
            for session in lock(&self.sessions).values_mut() {
                if let Some(preview) = &mut session.preview {
                    preview.show_again(&resent);
                }
            }
        }
        drop(queue);

        let mut sessions = lock(&self.sessions);
        for (player, session) in sessions.iter_mut() {
            let Some(preview) = &mut session.preview else {
                continue;
            };
            let player = server.get_player_by_uuid(*player);
            match player.filter(|player| Arc::ptr_eq(&player.world(), &preview.world)) {
                Some(player) => preview.tick(&player),
                None => session.preview = None,
            }
        }
    }
}

impl EventRwHandler<PlayerLeaveEvent> for Schematics {
    fn handle<'a>(
        &'a self,
        _: &'a Arc<Server>,
        event: &'a mut PlayerLeaveEvent,
    ) -> BoxFuture<'a, ()> {
        lock(&self.sessions).remove(&event.player.gameprofile.id);
        Box::pin(async {})
    }
}

impl EventRwHandler<ServerTickStartEvent> for Schematics {
    fn handle<'a>(
        &'a self,
        server: &'a Arc<Server>,
        _: &'a mut ServerTickStartEvent,
    ) -> BoxFuture<'a, ()> {
        self.tick(server);
        Box::pin(async {})
    }
}
