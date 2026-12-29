//! Parts of texts that several features or plugins show at the same time

use std::time::Duration;

pub use crate::host::player::ScreenText;
use crate::{
    Player, TextComponent, host::player::TextPart as ServerPart, scheduler::MILLIS_PER_TICK,
};

/// A part of the action bar, of the title of a boss bar or of the texts around the player list
///
/// There is only one action bar, so the last text wins. Parts share it: each one has a name to
/// change and to remove it, and a place among the others. Parts of other plugins are in there as
/// well. The server puts them together and only sends the text when it changes or would fade
///
/// ```rust,ignore
/// use std::time::Duration;
///
/// use puffkin_plugin_api::{
///     Player,
///     screen_text::{ScreenText, TextPart},
/// };
///
/// fn show(player: &Player, coins: u32) {
///     let coins = TextPart::new("coins", format!("<gold>{coins} coins"));
///     player.show_part(ScreenText::ActionBar, coins);
///     player.show_part(ScreenText::ActionBar, TextPart::new("area", "Spawn").place(1));
/// }
///
/// fn wait(player: &Player) {
///     // Covers the coins, which come back afterwards. The area stays
///     let wait = TextPart::new("wait", "<red>Wait a moment").lasting(Duration::from_secs(2));
///     player.show_part(ScreenText::ActionBar, wait);
/// }
/// ```
///
/// Parts go away when the player leaves or the plugin is unloaded
pub struct TextPart {
    name: String,
    text: TextComponent,
    place: i32,
    duration: Option<Duration>,
}

impl TextPart {
    /// Creates a part for place 0 that stays until it is removed
    ///
    /// It replaces the part of this plugin with the same name
    pub fn new(name: impl Into<String>, text: impl Into<TextComponent>) -> Self {
        Self {
            name: name.into(),
            text: text.into(),
            place: 0,
            duration: None,
        }
    }

    /// Where it is: from left to right, or from top to bottom around the player list
    ///
    /// Only one part of each place is visible, which is the newest one
    #[must_use]
    pub const fn place(mut self, place: i32) -> Self {
        self.place = place;
        self
    }

    /// How long it covers the parts of its place that stay
    #[must_use]
    pub const fn lasting(mut self, duration: Duration) -> Self {
        self.duration = Some(duration);
        self
    }
}

impl Player {
    /// Shows a part of a text on the screen, or changes the one with this name
    ///
    /// Bedrock has no texts around the player list
    pub fn show_part(&self, shown_in: ScreenText, part: TextPart) {
        let part = ServerPart {
            name: part.name,
            place: part.place,
            ticks: part.duration.map(|duration| {
                let ticks = duration.as_millis().div_ceil(MILLIS_PER_TICK.into());
                u32::try_from(ticks).unwrap_or(u32::MAX).max(1)
            }),
            text: part.text,
        };
        self.show_text_part(shown_in, part);
    }

    /// Removes a part that this plugin shows
    pub fn remove_part(&self, shown_in: ScreenText, name: &str) {
        self.remove_text_part(shown_in, name);
    }
}
