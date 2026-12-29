//! Placeholders like `%shop_balance%` in texts
//!
//! ```rust,ignore
//! // In the plugin `Shop`
//! placeholders::register("balance", async |request| {
//!     let player = request.player?;
//!     Some(format!("<gold>{} coins", balance_of(&player)))
//! })?;
//!
//! // In any plugin
//! player.set_tab_list_header_footer("You have %shop_balance%".into(), "".into());
//! ```
//!
//! The server has some of its own, such as `%player_name%`, and data packs can add more.
//! `/placeholder list` shows all of them
//!
//! # Where they work
//!
//! Every player sees their own values in the tab list, scoreboards, teams, boss bars, titles, signs,
//! names of entities, text displays and items. What stays on the screen gets new values about once
//! a second, so there is no need to set the text again
//!
//! Chat is different, because players write there as well. Call [`fill`] for a message of yours:
//!
//! ```rust,ignore
//! let text = placeholders::fill(Some(&player), "You have %shop_balance%").await;
//! player.send_system_message(text, false);
//! ```
//!
//! # Arguments
//!
//! A name can be followed by an underscore and more text, so `%shop_top_3%` asks the placeholder
//! `top` with the argument `3`. If there is also one with the name `top_3`, that one counts
//!
//! # Values from outside the server
//!
//! The server asks for a value once a second for every player who sees it, and players can wait for
//! it. Return what you have in memory and keep that up to date in a
//! [scheduled task](crate::scheduler), instead of asking a database here

pub use crate::host::placeholders::PlaceholderRequest;

use crate::{Player, Result, events, host::placeholders as host, text::TextComponent};

/// Registers the placeholder `%<plugin>_<name>%`, with the name of the plugin in lower case
///
/// Without a value, it stays as it is written. A later one with the same name replaces it, and
/// [`unregister_event_handler`](events::unregister_event_handler) takes the returned id
///
/// # Errors
///
/// If the name is empty, too long, or has a space or a `%`
pub fn register<T: Into<TextComponent>>(
    name: &str,
    value: impl AsyncFn(PlaceholderRequest) -> Option<T> + Send + Sync + 'static,
) -> Result<u32> {
    let id = events::register_raw(async move |event| {
        if let Ok(request) = event.placeholder_request()
            && let Some(value) = value(request).await
        {
            // Fails if the server did not wait for it
            let _ = event.set_placeholder_value(value.into());
        }
    });
    if let Err(error) = host::register(id, name) {
        events::unregister_event_handler(id);
        return Err(error);
    }
    Ok(id)
}

/// Fills in the placeholders of a text for a player, or for nobody in particular
///
/// The result keeps these values, also where the server would show new ones. What nobody knows stays
/// as it is written. Placeholders in the values stay as well, so a player can't bring some in with
/// their name
pub async fn fill(player: Option<&Player>, text: impl Into<TextComponent>) -> TextComponent {
    host::fill(player, &text.into()).await
}
