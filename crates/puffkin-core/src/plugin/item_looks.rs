//! How plugins make items look to a player.

use std::sync::{Arc, atomic::Ordering};

use puffkin_data::{item_look::ItemLook, item_stack::ItemStack};
use puffkin_macros::Event;
use tokio::sync::RwLock;

use super::{
    BoxFuture, DynEventHandler, EventPriority, Payload, PluginManager, QueuedEvent, handlers_of,
};
use crate::{entity::player::Player, server::Server};

/// A player is about to see an item. Handlers add to its look, and the item stays as it is.
///
/// The server asks once for each kind of item and remembers the answer until
/// [`Player::refresh_item_looks`].
#[derive(Event, Clone)]
pub struct ItemLookRequest {
    pub player: Arc<Player>,

    /// Always one of them. Stacks of different sizes have to look the same, or the client doesn't
    /// put them together.
    pub item: ItemStack,

    /// Whether it is a button in a menu of a plugin. Only handlers that want those get them.
    pub is_button: bool,

    /// What the plugins before made of it, see [`ItemLook::add`].
    pub look: ItemLook,
}

/// Lets a handler of [`ItemLookRequest`] say whether it also wants the buttons in menus.
pub struct ItemLookHandler<H> {
    handler: H,
    wants_buttons: bool,
}

impl<H> ItemLookHandler<H> {
    pub const fn new(handler: H, wants_buttons: bool) -> Self {
        Self {
            handler,
            wants_buttons,
        }
    }
}

impl<H: DynEventHandler> DynEventHandler for ItemLookHandler<H> {
    fn handle_dyn<'a>(&'a self, server: &'a Arc<Server>, event: QueuedEvent) -> BoxFuture<'a, ()> {
        self.handler.handle_dyn(server, event)
    }

    fn is_blocking(&self) -> bool {
        self.handler.is_blocking()
    }

    fn get_priority(&self) -> &EventPriority {
        self.handler.get_priority()
    }

    fn source(&self) -> Option<&str> {
        self.handler.source()
    }

    fn handler_id(&self) -> Option<u32> {
        self.handler.handler_id()
    }

    fn wants_buttons(&self) -> Option<bool> {
        Some(self.wants_buttons)
    }
}

impl PluginManager {
    pub(crate) fn has_item_looks(&self) -> bool {
        self.has_handlers::<ItemLookRequest>()
    }

    /// Counts up when a plugin starts or stops to change how items look.
    pub(crate) fn item_look_changes(&self) -> u32 {
        self.item_look_changes.load(Ordering::Acquire)
    }

    pub(super) fn note_item_look_change(&self, handler: &dyn DynEventHandler) {
        if handler.wants_buttons().is_some() {
            self.item_look_changes.fetch_add(1, Ordering::Release);
        }
    }

    /// Asks the plugins how an item looks to a player.
    pub async fn item_look(
        &self,
        server: &Arc<Server>,
        player: &Arc<Player>,
        item: &ItemStack,
        is_button: bool,
    ) -> ItemLook {
        let snapshot = self.handlers.load();
        let handlers = handlers_of(&snapshot, ItemLookRequest::get_name_static());
        let handlers = handlers.into_iter().flatten();
        let mut handlers: Vec<_> = handlers
            .filter(|handler| !is_button || handler.wants_buttons() == Some(true))
            .cloned()
            .collect();
        // Events reach the lowest first, but here the lines of the highest are on top.
        handlers.sort_by(|a, b| a.get_priority().cmp(b.get_priority()));
        drop(snapshot);
        if handlers.is_empty() {
            return ItemLook::default();
        }
        let request = ItemLookRequest {
            player: Arc::clone(player),
            item: item.copy_with_count(1),
            is_button,
            look: ItemLook::default(),
        };
        let slot = Arc::new(RwLock::new(Some(request)));
        Self::run_handlers(server, slot.clone(), &handlers).await;
        Self::take_event(&slot).look
    }
}
