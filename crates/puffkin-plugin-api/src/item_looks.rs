//! How items look to each player
//!
//! ```rust,ignore
//! // Players see for how much they can sell an item, wherever it is
//! item_looks::register(async |request| {
//!     let key = request.item.get_registry_key().await;
//!     let price = PRICES.get(&key)?;
//!     Some(ItemLook::new().line(format!("<gray>Sells for <gold>{price} coins")))
//! });
//! ```
//!
//! The items stay as they are. So they still stack with others, other plugins and data packs don't see
//! the lines, and nothing is left when the plugin is gone. That is the difference to
//! [`Item::lore`](crate::Item::lore)
//!
//! It works for the items in inventories, containers, trades and recipes, for those that lie on the
//! ground, and for those that a message shows. Bedrock players see it too, except in trades and recipes
//!
//! # When the server asks
//!
//! It asks once for each kind of item that a player sees, and remembers the answer. Call [`refresh`] if
//! something changes that the look depends on, such as a price or the class of the player:
//!
//! ```rust,ignore
//! LEVELS.insert(player.get_id(), level);
//! item_looks::refresh(&player);
//! ```
//!
//! The answer can't depend on the size of a stack. Players could not put two together otherwise, so the
//! item in the request is always a single one
//!
//! Players wait for the answer, and the recipe book asks for more than 1000 items at once when they open
//! it. Return what you have in memory and load it when they join, instead of asking a database here
//!
//! # Several plugins
//!
//! The lines of all plugins are shown, those with a higher [`EventPriority`] first. It also decides
//! whose name, color and frame counts. See [`register_with`]
//!
//! Buttons in a [`Menu`](crate::Menu) stay as they are, because their text belongs to the plugin that
//! has the menu
//!
//! # Colors
//!
//! Lines without a color look like every other description, which `[item_text]` in the settings of the
//! server decides. Give them a color if they should stand out

pub use crate::host::event::{ItemLookRequest, ItemNameColor};

use crate::{
    EventPriority, Player, TextComponent,
    common::{NamedColor, RgbColor},
    data_components::DataComponent,
    events,
    host::{event::ItemLook as HostLook, item_looks as host},
};

/// How an item looks to a player, on top of what it has itself
///
/// What is not set stays as it is
#[derive(Default)]
#[must_use]
pub struct ItemLook {
    name: Option<TextComponent>,
    name_color: Option<ItemNameColor>,
    lines: Vec<TextComponent>,
    replaces_lore: bool,
    hidden: Vec<DataComponent>,
    frame: Option<String>,
}

impl ItemLook {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a line below the description of the item
    pub fn line(mut self, line: impl Into<TextComponent>) -> Self {
        self.lines.push(line.into());
        self
    }

    /// Adds lines below the description of the item
    pub fn lines<T: Into<TextComponent>>(mut self, lines: impl IntoIterator<Item = T>) -> Self {
        self.lines.extend(lines.into_iter().map(Into::into));
        self
    }

    /// Leaves out the description of the item itself, and shows only the lines from plugins
    pub const fn replace_lore(mut self) -> Self {
        self.replaces_lore = true;
        self
    }

    /// Shows another name. An anvil shows it as well, but keeps the real one unless the player types
    /// something
    pub fn name(mut self, name: impl Into<TextComponent>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Colors the name, unless it has a color of its own
    ///
    /// Bedrock players see it on items without a custom name only if their game is in English. Set a
    /// [`name`](Self::name) as well if that matters
    pub fn name_color(mut self, color: impl Into<ItemNameColor>) -> Self {
        self.name_color = Some(color.into());
        self
    }

    /// Leaves components out of the tooltip, such as [`DataComponent::AttributeModifiers`]. Bedrock
    /// shows them anyway
    pub fn hide(mut self, components: impl IntoIterator<Item = DataComponent>) -> Self {
        self.hidden.extend(components);
        self
    }

    /// Shows the tooltip in a frame from a resource pack, such as `shop:rare` for
    /// `assets/shop/textures/gui/sprites/tooltip/rare_frame.png`. Bedrock has none
    pub fn frame(mut self, style: impl Into<String>) -> Self {
        self.frame = Some(style.into());
        self
    }
}

impl From<NamedColor> for ItemNameColor {
    fn from(color: NamedColor) -> Self {
        Self::Named(color)
    }
}

impl From<RgbColor> for ItemNameColor {
    fn from(color: RgbColor) -> Self {
        Self::Rgb(color)
    }
}

/// Decides how items look to players, see the [module docs](self)
///
/// Without a look, the item stays as it is. [`unregister_event_handler`] takes the returned id
///
/// [`unregister_event_handler`]: events::unregister_event_handler
pub fn register(
    look: impl AsyncFn(ItemLookRequest) -> Option<ItemLook> + Send + Sync + 'static,
) -> u32 {
    register_with(EventPriority::Normal, false, look)
}

/// Like [`register`], with a priority. `wants_buttons` also asks for the buttons in the menus of all
/// plugins, for which [`ItemLookRequest::is_button`] is set
pub fn register_with(
    priority: EventPriority,
    wants_buttons: bool,
    look: impl AsyncFn(ItemLookRequest) -> Option<ItemLook> + Send + Sync + 'static,
) -> u32 {
    let id = events::register_raw(async move |event| {
        if let Ok(request) = event.item_look_request()
            && let Some(look) = look(request).await
            && let Err(error) = event.set_item_look(look.into())
        {
            tracing::warn!("An item keeps its look: {error}");
        }
    });
    host::register(id, priority, wants_buttons);
    id
}

/// Asks all plugins again how items look to a player, and shows them again, also in an open menu
///
/// Several calls in one tick count as one, so there is no need to save them up
pub fn refresh(player: &Player) {
    host::refresh(player);
}

impl From<ItemLook> for HostLook {
    fn from(look: ItemLook) -> Self {
        Self {
            name: look.name,
            name_color: look.name_color,
            lore: look.lines,
            replaces_lore: look.replaces_lore,
            hidden: look.hidden,
            tooltip_style: look.frame,
        }
    }
}
