//! The placeholders that plugins fill in.

use std::{slice, sync::Arc};

use puffkin_macros::Event;
use puffkin_util::text::{TextComponent, placeholder::is_placeholder_name};
use tokio::sync::RwLock;

use super::{BoxFuture, DynEventHandler, EventPriority, Payload, PluginManager, QueuedEvent};
use crate::{entity::player::Player, server::Server};

/// A text has a placeholder of a plugin, whose handler sets the value.
#[derive(Event, Clone)]
pub struct PlaceholderRequest {
    /// Who the text is for, if it is for one player.
    pub player: Option<Arc<Player>>,

    /// What follows the name: `3` in `%shop_top_3%` for the placeholder `top` of the plugin `shop`.
    pub argument: Option<String>,

    /// The placeholder stays as it is written without one.
    pub value: Option<TextComponent>,
}

/// Lets a handler of [`PlaceholderRequest`] fill in one placeholder.
pub struct PlaceholderHandler<H> {
    name: String,
    handler: H,
}

impl<H> PlaceholderHandler<H> {
    pub(crate) fn new(plugin: &str, name: &str, handler: H) -> Result<Self, String> {
        let full_name = format!("{}_{name}", plugin.to_ascii_lowercase());
        if name.is_empty() || !is_placeholder_name(&full_name) {
            return Err(format!("`{name}` can't be the name of a placeholder"));
        }
        Ok(Self {
            name: full_name,
            handler,
        })
    }
}

impl<H: DynEventHandler> DynEventHandler for PlaceholderHandler<H> {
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

    fn placeholder(&self) -> Option<&str> {
        Some(&self.name)
    }
}

/// A placeholder in a text that a plugin fills in.
pub(crate) struct PluginPlaceholder {
    handler: Arc<dyn DynEventHandler>,
    argument: Option<String>,
}

impl PluginPlaceholder {
    pub(crate) async fn value(
        &self,
        server: &Arc<Server>,
        player: Option<&Arc<Player>>,
    ) -> Option<TextComponent> {
        let request = PlaceholderRequest {
            player: player.cloned(),
            argument: self.argument.clone(),
            value: None,
        };
        let slot = Arc::new(RwLock::new(Some(request)));
        PluginManager::run_handlers(server, slot.clone(), slice::from_ref(&self.handler)).await;
        PluginManager::take_event(&slot).value
    }
}

impl PluginManager {
    /// Finds the placeholder that is `written` in a text. The longest name that fits counts, and
    /// the last one registered of the same.
    pub(crate) fn find_placeholder(&self, written: &str) -> Option<PluginPlaceholder> {
        let handlers = self.handlers.load();
        let (_, handler, argument) = handlers
            .get(PlaceholderRequest::get_name_static())?
            .iter()
            .filter_map(|handler| {
                let name = handler.placeholder()?;
                let rest = written.strip_prefix(name)?;
                let argument = match rest {
                    "" => None,
                    rest => Some(rest.strip_prefix('_')?),
                };
                Some((name.len(), handler, argument))
            })
            .max_by_key(|(length, ..)| *length)?;
        Some(PluginPlaceholder {
            handler: Arc::clone(handler),
            argument: argument.map(str::to_owned),
        })
    }

    pub(crate) fn placeholder_names(&self) -> Vec<String> {
        let handlers = self.handlers.load();
        handlers
            .get(PlaceholderRequest::get_name_static())
            .into_iter()
            .flatten()
            .filter_map(|handler| handler.placeholder().map(str::to_owned))
            .collect()
    }
}
