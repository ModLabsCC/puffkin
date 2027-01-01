//! Event handlers
//!
//! # How an event reaches your code
//!
//! The server fires an event, the host calls the `handle-event(id, server, event)` export, and
//! the dispatcher looks `id` up in the table that [`Context::register_event_handler`] filled; your
//! [`EventHandler`] gets an [`EventRef`] to the live event and reads or edits it through that
//!
//! The event is a borrowed host resource, not a value that moves through the call. It stays
//! valid for the whole callback, awaits included, and the host takes it back when the handler
//! returns
//!
//! # Waiting for something outside the server
//!
//! A handler can await the answer of another service, but the server does not always wait for it:
//!
//! * A notification handler cannot change the event, so the server goes on without it
//! * A blocking handler can take the time it needs when only one player waits for the event, as
//!   when they join, chat or leave
//! * For all other events the server stands still. It goes on once a blocking handler has waited
//!   one second, or at once if an earlier call of the same handler still waits
//!
//! The handler then keeps running, but the event is over: [`EventRef::get`] and [`EventRef::set`]
//! fail with [`EventAccessError`]. So read the event before you wait, and keep what you need to
//! decide at hand
//!
//! # Events that the plugin causes itself
//!
//! A plugin also gets the events of its own calls. A call that it awaits, such as
//! [`Player::teleport`](crate::player::Player::teleport), returns when their handlers are done. A
//! call without `await`, such as
//! [`Player::set_velocity`](crate::player::Player::set_velocity), cannot wait for a handler. If a
//! plugin listens to its event, the call returns at once and takes effect right after that
//!
//! # Reading and editing
//!
//! An event kind is the WIT record for that event, such as [`PlayerChatEvent`]
//! [`EventRef::get`] reads the whole record and [`EventRef::set`] writes it back, and a `set`
//! takes effect immediately, so later handlers for the same event see it
//!
//! `blocking` on registration decides whether `set` is allowed: a blocking handler can edit the
//! event, and a notification handler gets an [`EventAccessError`] from `set`, which makes a
//! notification that tries to change the event visible instead of silently ignored
//!
//! # Where to look
//!
//! * [`Context::listen`] and [`Context::listen_mut`] take a closure
//! * [`EventHandler`] is the trait for handlers that need more, such as another priority
//! * [`Context::register_event_handler`] registers it and explains `blocking`
//! * [`unregister_event_handler`] drops a handler again

use std::{
    fmt,
    marker::PhantomData,
    ops::{Deref, DerefMut},
    sync::Arc,
};

pub use crate::host::event::{
    AnvilDamageCause, ClosedBlock, ContainerDetails, DragDetails, DragKind, DraggedSlot, Event,
    EventPriority, EventType, ListedPlayer, TeleportCause, TeleportDetails,
};
use crate::{
    Context, Entity, Server,
    item_stack::ItemStack,
    registry::{LocalBoxFuture, Registry},
};

static EVENT_HANDLERS: Registry<dyn ErasedEventHandler> = Registry::new();

/// The host refused a read or a write of an event
///
/// Reading fails when the event is a different kind than the one asked for, or when the server
/// went on without the handler because it waited for something else. Writing also fails when the
/// handler was registered as a notification and so may not edit the event
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EventAccessError;

impl fmt::Display for EventAccessError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the event is over, is a different kind or cannot be edited by this handler")
    }
}

impl std::error::Error for EventAccessError {}

/// A kind of event the host can dispatch, implemented by the WIT record for that event
///
/// Every record in the WIT `event` resource has an implementation, so you name an event by its
/// record: `EventHandler<PlayerChatEvent>`
pub trait EventKind: Sized {
    /// What the record is called
    const NAME: &'static str;

    /// Tells the host to call the handler with this id for every event of this kind
    fn register(context: &Context, handler_id: u32, priority: EventPriority, blocking: bool);

    /// Reads this kind of record from the event
    ///
    /// # Errors
    ///
    /// Returns [`EventAccessError`] when the event is a different kind
    fn get(event: &Event) -> Result<Self, EventAccessError>;

    /// Writes this record into the event, replacing what the host holds
    ///
    /// # Errors
    ///
    /// Returns [`EventAccessError`] when the event is a different kind or the handler is not
    /// allowed to edit it
    fn set(self, event: &Event) -> Result<(), EventAccessError>;
}

/// A handler's view of the event being dispatched
///
/// It borrows the host's event for the length of the callback, so it cannot be kept past the
/// handler
pub struct EventRef<'a, E> {
    event: &'a Event,
    _kind: PhantomData<fn() -> E>,
}

impl EventRef<'_, PlayerTeleportEvent> {
    /// Reads the requested rotation and cause of this teleport.
    ///
    /// # Errors
    /// Returns [`EventAccessError`] if the host rejects the read.
    pub fn teleport_details(&self) -> Result<TeleportDetails, EventAccessError> {
        self.event.teleport_details().map_err(|()| EventAccessError)
    }

    /// Updates the rotation and cause without replacing the destination.
    ///
    /// # Errors
    /// Returns [`EventAccessError`] for a read-only notification.
    pub fn set_teleport_details(&self, details: TeleportDetails) -> Result<(), EventAccessError> {
        self.event
            .set_teleport_details(details)
            .map_err(|()| EventAccessError)
    }
}

impl EventRef<'_, BlockBreakEvent> {
    /// Whether the player has the right tool for the block, or the block needs none. Without a player,
    /// that is `false`
    ///
    /// # Errors
    ///
    /// Returns [`EventAccessError`] when the event is over
    pub fn has_right_tool(&self) -> Result<bool, EventAccessError> {
        self.event.has_right_tool().map_err(|()| EventAccessError)
    }
}

impl EventRef<'_, ServerListPingEvent> {
    /// Reads the names that the server list shows when the mouse is over the player count
    ///
    /// When many players are online, these are only some of them. Players who do not want to be
    /// listed have another name and a UUID of zeros. The list is empty if the server hides the
    /// names of all players
    ///
    /// # Errors
    ///
    /// Returns [`EventAccessError`] when the event is over
    pub fn listed_players(&self) -> Result<Vec<ListedPlayer>, EventAccessError> {
        self.event.listed_players().map_err(|()| EventAccessError)
    }

    /// Changes those names. Each one is a line of its own and does not have to be a player. The
    /// player count stays the same, it is in the record
    ///
    /// # Errors
    ///
    /// Returns [`EventAccessError`] when the event is over, or when this handler was registered as
    /// a notification
    pub fn set_listed_players(&self, players: &[ListedPlayer]) -> Result<(), EventAccessError> {
        self.event
            .set_listed_players(players)
            .map_err(|()| EventAccessError)
    }
}

/// An event of a furnace, a brewing stand or a hopper
///
/// Its record names a position and at most the names of items.
/// [`EventRef::container_details`] adds the world and the real stacks
pub trait ContainerEvent: EventKind {}

macro_rules! container_events {
    ($($event:ident),+ $(,)?) => {
        $(impl ContainerEvent for $event {})+
    };
}

container_events!(
    BrewEvent,
    BrewingStandFuelEvent,
    BrewingStartEvent,
    FurnaceBurnEvent,
    FurnaceExtractEvent,
    FurnaceSmeltEvent,
    FurnaceStartSmeltEvent,
    HopperInventorySearchEvent,
    InventoryMoveItemEvent,
    InventoryPickupItemEvent,
);

impl<E: ContainerEvent> EventRef<'_, E> {
    /// Reads the world of this event, the items that go in and those that come out
    ///
    /// # Errors
    ///
    /// Returns [`EventAccessError`] when the event is over
    pub fn container_details(&self) -> Result<ContainerDetails, EventAccessError> {
        self.event
            .container_details()
            .map_err(|()| EventAccessError)
    }
}

impl EventRef<'_, FurnaceSmeltEvent> {
    /// Changes what comes out of the furnace, with [`None`] for nothing. The item that was smelted
    /// is used up either way
    ///
    /// The furnace stops when this no longer fits into its output, like it does with a recipe
    ///
    /// Call it after [`set`](Self::set), which replaces the result again when its record names
    /// another item
    ///
    /// # Errors
    ///
    /// Says what is wrong when the stack is larger than its item allows, or when this handler was
    /// registered as a notification
    pub fn set_result(&self, result: Option<ItemStack>) -> Result<(), String> {
        self.event.set_container_results(vec![result])
    }
}

impl EventRef<'_, BrewEvent> {
    /// Changes what is in the three slots for bottles afterwards, with [`None`] for nothing
    ///
    /// Start from the `results` of [`container_details`](Self::container_details) to keep the
    /// bottles that you do not change
    ///
    /// # Errors
    ///
    /// Says what is wrong when a stack is larger than its item allows, or when this handler was
    /// registered as a notification
    pub fn set_results(&self, results: [Option<ItemStack>; 3]) -> Result<(), String> {
        self.event.set_container_results(results.into())
    }
}

impl EventRef<'_, PlayerDropItemEvent> {
    /// Reads the item that the player wants to drop, with its whole stack
    ///
    /// It is not in the world yet. Its ID and UUID stay the same, so remember them to find the item
    /// again after the event. An item from an open inventory has already left its slot, and goes
    /// back if you cancel the event
    ///
    /// # Errors
    ///
    /// Returns [`EventAccessError`] when the event is over
    pub fn item(&self) -> Result<Entity, EventAccessError> {
        self.event.dropped_item().map_err(|()| EventAccessError)
    }
}

impl EventRef<'_, InventoryDragEvent> {
    /// Reads which slots get what, and what stays on the cursor
    ///
    /// The event happens for each step of a drag. Only the last step changes slots, for all others
    /// this is [`None`]. A drag over a single slot is a click for the game, so a right click with a
    /// bundle still takes an item out of the bundle
    ///
    /// # Errors
    ///
    /// Returns [`EventAccessError`] when the event is over
    pub fn details(&self) -> Result<Option<DragDetails>, EventAccessError> {
        self.event.drag_details().map_err(|()| EventAccessError)
    }
}

impl EventRef<'_, InventoryCloseEvent> {
    /// Reads which block's window the player closed. [`None`] for windows without a block, such as
    /// those of plugins and minecarts
    ///
    /// # Errors
    ///
    /// Returns [`EventAccessError`] when the event is over
    pub fn block(&self) -> Result<Option<ClosedBlock>, EventAccessError> {
        self.event.closed_block().map_err(|()| EventAccessError)
    }
}

impl<'a, E: EventKind> EventRef<'a, E> {
    fn new(event: &'a Event) -> Self {
        Self {
            event,
            _kind: PhantomData,
        }
    }

    /// Reads the whole event record from the host
    ///
    /// Every call builds the record again, resource handles included, so read it once and keep it
    /// instead of calling this repeatedly
    ///
    /// # Errors
    ///
    /// Returns [`EventAccessError`] when the host dispatched a different kind of event than this
    /// handler was registered for
    pub fn get(&self) -> Result<E, EventAccessError> {
        E::get(self.event)
    }

    /// Replaces the event record on the host with `data`
    ///
    /// The change is visible to later handlers right away. The record is moved, including any
    /// resource handles in it
    ///
    /// # Errors
    ///
    /// Returns [`EventAccessError`] when this handler was registered as a notification
    pub fn set(&self, data: E) -> Result<(), EventAccessError> {
        data.set(self.event)
    }

    /// Reads the record, applies `change` and writes it back
    ///
    /// `change` is synchronous. To await between the read and the write, use [`get`](Self::get)
    /// and [`set`](Self::set)
    ///
    /// # Errors
    ///
    /// Returns [`EventAccessError`] if either the read or the write is refused
    pub fn update(&self, change: impl FnOnce(&mut E)) -> Result<(), EventAccessError> {
        let mut data = self.get()?;
        change(&mut data);
        self.set(data)
    }

    /// The underlying host resource, for calls this wrapper does not cover
    #[must_use]
    pub const fn raw(&self) -> &'a Event {
        self.event
    }
}

/// A handler for one kind of event
///
/// Register an implementation with [`Context::register_event_handler`]
///
/// # Examples
///
/// A handler that awaits a permission check before it decides whether the chat goes through:
///
/// ```rust,ignore
/// struct ChatGuard;
///
/// impl EventHandler<PlayerChatEvent> for ChatGuard {
///     async fn handle(&self, _server: Server, event: EventRef<'_, PlayerChatEvent>) {
///         let Ok(mut chat) = event.get() else { return };
///         if !chat.player.has_permission("chat.send".to_string()).await {
///             chat.cancelled = true;
///             let _ = event.set(chat);
///         }
///     }
/// }
/// ```
#[allow(async_fn_in_trait, reason = "guest futures are intentionally not Send")]
pub trait EventHandler<E: EventKind>: Send + Sync + 'static {
    /// Handles one dispatch of the event
    ///
    /// The server handle is owned and the event is borrowed for the whole call, so the handler can
    /// suspend as often as it needs to. Nothing is returned: edits go through [`EventRef::set`].
    /// The [module docs](self) say how long the server waits for a handler
    ///
    /// # Reentry
    ///
    /// The host can start another dispatch while this one is suspended, which is why the receiver
    /// is `&self`; shared mutable state needs interior mutability, and no lock guard may be held
    /// across an await
    async fn handle(&self, server: Server, event: EventRef<'_, E>);
}

trait ErasedEventHandler: Send + Sync {
    fn handle_erased<'a>(&'a self, server: Server, event: &'a Event) -> LocalBoxFuture<'a, ()>;
}

struct HandlerWrapper<E, H> {
    handler: H,
    _kind: PhantomData<fn() -> E>,
}

impl<E: EventKind, H: EventHandler<E>> ErasedEventHandler for HandlerWrapper<E, H> {
    fn handle_erased<'a>(&'a self, server: Server, event: &'a Event) -> LocalBoxFuture<'a, ()> {
        Box::pin(self.handler.handle(server, EventRef::new(event)))
    }
}

/// The event a closure of [`Context::listen_mut`] may change
///
/// It reads and writes like the record itself. The server only gets it back if something in it was
/// borrowed mutably, so a handler that leaves most events alone does not pay for a second call
pub struct EventMut<E> {
    data: E,
    changed: bool,
}

impl<E> Deref for EventMut<E> {
    type Target = E;

    fn deref(&self) -> &E {
        &self.data
    }
}

impl<E> DerefMut for EventMut<E> {
    fn deref_mut(&mut self) -> &mut E {
        self.changed = true;
        &mut self.data
    }
}

struct Watcher<E, F> {
    handler: F,
    _kind: PhantomData<fn() -> E>,
}

impl<E, F> ErasedEventHandler for Watcher<E, F>
where
    E: EventKind,
    F: AsyncFn(Server, E) + Send + Sync,
{
    fn handle_erased<'a>(&'a self, server: Server, event: &'a Event) -> LocalBoxFuture<'a, ()> {
        Box::pin(async move {
            if let Ok(data) = E::get(event) {
                (self.handler)(server, data).await;
            }
        })
    }
}

struct Editor<E, F> {
    handler: F,
    _kind: PhantomData<fn() -> E>,
}

impl<E, F> ErasedEventHandler for Editor<E, F>
where
    E: EventKind,
    F: AsyncFn(Server, &mut EventMut<E>) + Send + Sync,
{
    fn handle_erased<'a>(&'a self, server: Server, event: &'a Event) -> LocalBoxFuture<'a, ()> {
        Box::pin(async move {
            let Ok(data) = E::get(event) else { return };
            let mut data = EventMut {
                data,
                changed: false,
            };
            (self.handler)(server, &mut data).await;
            if data.changed && data.data.set(event).is_err() {
                tracing::warn!(
                    "A change to {} came too late, because its handler waited for too long",
                    E::NAME
                );
            }
        })
    }
}

struct RawHandler<F>(F);

impl<F: AsyncFn(&Event) + Send + Sync> ErasedEventHandler for RawHandler<F> {
    fn handle_erased<'a>(&'a self, _server: Server, event: &'a Event) -> LocalBoxFuture<'a, ()> {
        Box::pin((self.0)(event))
    }
}

/// Listens for this crate itself, which has no [`Context`] when it needs an event
pub(crate) fn listen_raw(
    event_type: EventType,
    blocking: bool,
    handler: impl AsyncFn(&Event) + Send + Sync + 'static,
) {
    let id = register_raw(handler);
    crate::host::event::register_handler(id, event_type, EventPriority::Normal, blocking);
}

/// The id of a handler that the server does not know yet
pub(crate) fn register_raw(handler: impl AsyncFn(&Event) + Send + Sync + 'static) -> u32 {
    EVENT_HANDLERS.register(Arc::new(RawHandler(handler)))
}

pub(crate) async fn dispatch(event_id: u32, server: Server, event: &Event) {
    // The registry lock is released before the handler runs
    if let Some(handler) = EVENT_HANDLERS.get(event_id) {
        handler.handle_erased(server, event).await;
    }
}

impl Context {
    /// Registers an event handler and returns its handler id
    ///
    /// The handler is stored in this crate's table under the id, and the host is told the id, the
    /// event type, the priority and `blocking`; registering is a synchronous host call, and only
    /// the handler is async
    ///
    /// The handler lives until [`unregister_event_handler`] is called or the plugin unloads
    ///
    /// `blocking` says whether the handler may edit the event, and it does not say the callback
    /// blocks an operating system thread: a blocking handler's [`EventRef::set`] changes the
    /// event, and a notification handler's `set` fails with [`EventAccessError`]
    ///
    /// `event_priority` decides when this handler runs relative to the others for the same event
    ///
    /// # Examples
    ///
    /// ```rust,ignore
    /// context.register_event_handler::<PlayerChatEvent, _>(
    ///     ChatGuard,
    ///     EventPriority::Normal,
    ///     true,
    /// );
    /// ```
    pub fn register_event_handler<E, H>(
        &self,
        handler: H,
        event_priority: EventPriority,
        blocking: bool,
    ) -> u32
    where
        E: EventKind + 'static,
        H: EventHandler<E>,
    {
        let handler = Arc::new(HandlerWrapper {
            handler,
            _kind: PhantomData::<fn() -> E>,
        });
        self.register_erased::<E>(handler, event_priority, blocking)
    }

    /// Calls a closure for every event of one kind and returns its handler id
    ///
    /// The closure gets the event as it was, and the server does not wait for it. To change or
    /// cancel an event, use [`listen_mut`](Self::listen_mut)
    ///
    /// The priority is [`EventPriority::Normal`]. [`unregister_event_handler`] takes the id
    ///
    /// # Examples
    ///
    /// ```rust,ignore
    /// context.listen::<PlayerJoinEvent>(async |_server, join| {
    ///     let text = TextComponent::text("Good to see you!");
    ///     join.player.send_system_message(text, false);
    /// });
    /// ```
    pub fn listen<E: EventKind + 'static>(
        &self,
        handler: impl AsyncFn(Server, E) + Send + Sync + 'static,
    ) -> u32 {
        let handler = Arc::new(Watcher {
            handler,
            _kind: PhantomData::<fn() -> E>,
        });
        self.register_erased::<E>(handler, EventPriority::Normal, false)
    }

    /// Calls a closure that can change or cancel every event of one kind and returns its handler id
    ///
    /// The server waits for the closure and then takes over what it changed. If the closure waits
    /// for something outside the server, the [module docs](self) say when that is too late. The
    /// change is lost then, and the log says so
    ///
    /// Write it as `async |server, event| { .. }`. The event is borrowed, so `|server, event| async
    /// move { .. }` does not compile here
    ///
    /// The priority is [`EventPriority::Normal`]. [`unregister_event_handler`] takes the id
    ///
    /// # Examples
    ///
    /// ```rust,ignore
    /// context.listen_mut::<PlayerChatEvent>(async |_server, chat| {
    ///     if !chat.player.has_permission("chat.send".into()).await {
    ///         chat.cancelled = true;
    ///     }
    /// });
    /// ```
    pub fn listen_mut<E: EventKind + 'static>(
        &self,
        handler: impl AsyncFn(Server, &mut EventMut<E>) + Send + Sync + 'static,
    ) -> u32 {
        let handler = Arc::new(Editor {
            handler,
            _kind: PhantomData::<fn() -> E>,
        });
        self.register_erased::<E>(handler, EventPriority::Normal, true)
    }

    fn register_erased<E: EventKind>(
        &self,
        handler: Arc<dyn ErasedEventHandler>,
        event_priority: EventPriority,
        blocking: bool,
    ) -> u32 {
        let id = EVENT_HANDLERS.register(handler);
        E::register(self, id, event_priority, blocking);
        id
    }
}

/// Drops the handler registered under `handler_id` and returns whether there was one
///
/// The handler, and everything its struct owns, is released; a dispatch already running keeps its
/// own handle and finishes
pub fn unregister_event_handler(handler_id: u32) -> bool {
    let was_registered = EVENT_HANDLERS.take(handler_id).is_some();
    if was_registered {
        crate::host::event::unregister_handler(handler_id);
    }
    was_registered
}

macro_rules! event_kind {
    (
        $record:ident, $get:ident, $set:ident($($by_ref:tt)?),
        |$context:ident, $id:ident, $priority:ident, $blocking:ident| $register:expr
    ) => {
        pub use crate::host::event::$record;

        impl EventKind for $record {
            const NAME: &'static str = stringify!($record);

            fn register(
                $context: &Context,
                $id: u32,
                $priority: EventPriority,
                $blocking: bool,
            ) {
                $register;
            }

            fn get(event: &Event) -> Result<Self, EventAccessError> {
                event.$get().map_err(|()| EventAccessError)
            }

            fn set(self, event: &Event) -> Result<(), EventAccessError> {
                event.$set($($by_ref)? self).map_err(|()| EventAccessError)
            }
        }
    };
}

// Implements `EventKind` for each record and re-exports it from this module
macro_rules! event_kinds {
    (
        by_value { $($vrecord:ident => $vvariant:ident, $vget:ident, $vset:ident;)* }
        by_ref { $($rrecord:ident => $rvariant:ident, $rget:ident, $rset:ident;)* }
        own_registration { $($orecord:ident => $oregister:ident, $oget:ident, $oset:ident;)* }
    ) => {
        $(event_kind!($vrecord, $vget, $vset(), |context, id, priority, blocking| {
            context.register_event(id, EventType::$vvariant, priority, blocking)
        });)*
        $(event_kind!($rrecord, $rget, $rset(&), |context, id, priority, blocking| {
            context.register_event(id, EventType::$rvariant, priority, blocking)
        });)*
        $(event_kind!($orecord, $oget, $oset(), |_context, id, priority, blocking| {
            crate::host::event::$oregister(id, priority, blocking)
        });)*

        #[cfg(test)]
        pub(super) const KIND_GETTERS: &[&str] =
            &[$(stringify!($vget),)* $(stringify!($rget),)* $(stringify!($oget),)*];
    };
}

mod kinds;
pub use kinds::*;

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::kinds::KIND_GETTERS;

    #[test]
    fn every_event_in_the_wit_has_a_kind() {
        let wit = include_str!("../../puffkin-plugin-wit/v0.2/event.wit");
        let resource = wit.split("resource event {").nth(1).unwrap_or_default();
        let in_wit: BTreeSet<String> = resource
            .lines()
            .filter_map(|line| line.trim().strip_prefix("get-"))
            .filter_map(|rest| rest.split(':').next())
            .map(|name| format!("get_{}", name.replace('-', "_")))
            .collect();
        let in_sdk: BTreeSet<String> = KIND_GETTERS.iter().map(|name| (*name).to_owned()).collect();

        assert!(
            !in_wit.is_empty(),
            "found no get- methods in the event resource"
        );
        let missing: Vec<_> = in_wit.difference(&in_sdk).collect();
        assert!(
            missing.is_empty(),
            "events in event.wit with no kind in events/kinds.rs: {missing:?}"
        );
    }
}
