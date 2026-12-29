//! Texts on the screen that several parts share, also those of different plugins.

use std::sync::{MutexGuard, PoisonError};

use puffkin_protocol::java::client::play::CTabList;
use puffkin_util::text::TextComponent;
use uuid::Uuid;

use super::Player;
use crate::world::bossbar::Bossbar;

/// How long a client shows a text in the action bar before that fades.
const ACTION_BAR_TICKS: u32 = 40;
/// The text comes again this many ticks before it fades, so that nobody sees a delay.
const REFRESHED_EARLY: u32 = 10;
/// Between two parts on the same line.
const GAP: &str = "   ";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenText {
    ActionBar,
    /// The title of a boss bar that all parts share.
    BossBar,
    /// Lines above the player list.
    TabListHeader,
    /// Lines below the player list.
    TabListFooter,
}

pub struct TextPart {
    /// The plugin that shows it. Others can use the same name.
    pub owner: String,
    pub name: String,
    /// The part with the lowest one comes first. Only one part of each place is visible.
    pub place: i32,
    /// How long it covers the other parts of its place. `None` lasts until it is removed.
    pub ticks: Option<u32>,
    pub text: TextComponent,
}

#[derive(Default)]
pub struct ScreenTexts {
    action_bar: ActionBar,
    boss_bar: Parts,
    shown_boss_bar: Option<Uuid>,
    header: Parts,
    footer: Parts,
}

/// The parts of one text, the newest one is the last.
#[derive(Default)]
struct Parts {
    parts: Vec<TextPart>,
    is_changed: bool,
}

#[derive(Default)]
struct ActionBar {
    parts: Parts,
    /// Ticks until the text fades and until something else in its place does.
    refreshed_in: u32,
    covered_for: u32,
}

impl Parts {
    fn set(&mut self, part: TextPart) {
        self.is_changed = true;
        let known = (self.parts.iter())
            .position(|known| known.name == part.name && known.owner == part.owner);
        if let Some(index) = known {
            let known = &mut self.parts[index];
            // A new text does not bring it in front of another part
            if known.place == part.place && known.ticks.is_none() && part.ticks.is_none() {
                *known = part;
                return;
            }
            self.parts.remove(index);
        }
        self.parts.push(part);
    }

    fn remove(&mut self, is_removed: impl Fn(&TextPart) -> bool) {
        let count = self.parts.len();
        self.parts.retain(|part| !is_removed(part));
        self.is_changed |= self.parts.len() != count;
    }

    /// Returns whether the text is another one than a tick ago.
    fn tick(&mut self) -> bool {
        for ticks in self.parts.iter_mut().filter_map(|part| part.ticks.as_mut()) {
            *ticks = ticks.saturating_sub(1);
        }
        let is_changed = std::mem::take(&mut self.is_changed);
        // It was visible for all of its ticks once there are none left in the next one
        self.remove(|part| part.ticks == Some(0));
        is_changed
    }

    fn visible(&self) -> Vec<&TextComponent> {
        let mut places: Vec<_> = self.parts.iter().map(|part| part.place).collect();
        places.sort_unstable();
        places.dedup();
        (places.into_iter())
            .filter_map(|place| {
                let mut parts = self.parts.iter().filter(|part| part.place == place);
                // The newest of those that go away again, or else of those that stay
                parts
                    .clone()
                    .rfind(|part| part.ticks.is_some())
                    .or_else(|| parts.next_back())
            })
            .map(|part| &part.text)
            .collect()
    }

    fn text(&self, separator: &'static str) -> Option<TextComponent> {
        join(self.visible(), separator)
    }
}

fn join<'a>(
    texts: impl IntoIterator<Item = &'a TextComponent>,
    separator: &'static str,
) -> Option<TextComponent> {
    texts.into_iter().fold(None, |joined, text| {
        // The style of one does not go on in the next one
        let joined = joined.map_or_else(TextComponent::empty, |joined: TextComponent| {
            joined.add_child(TextComponent::text(separator))
        });
        Some(joined.add_child(text.clone()))
    })
}

impl ActionBar {
    /// Returns what to send in this tick.
    fn tick(&mut self) -> Option<TextComponent> {
        let is_changed = self.parts.tick();
        self.refreshed_in = self.refreshed_in.saturating_sub(1);
        if self.covered_for > 0 {
            self.covered_for -= 1;
            self.parts.is_changed |= is_changed;
            return None;
        }
        let text = self.parts.text(GAP);
        if !is_changed && (text.is_none() || self.refreshed_in > 0) {
            return None;
        }
        self.refreshed_in = ACTION_BAR_TICKS - REFRESHED_EARLY;
        Some(text.unwrap_or_else(TextComponent::empty))
    }
}

impl ScreenTexts {
    const fn parts_mut(&mut self, shown_in: ScreenText) -> &mut Parts {
        match shown_in {
            ScreenText::ActionBar => &mut self.action_bar.parts,
            ScreenText::BossBar => &mut self.boss_bar,
            ScreenText::TabListHeader => &mut self.header,
            ScreenText::TabListFooter => &mut self.footer,
        }
    }
}

impl Player {
    /// Shows a part of a text, or changes it if its owner has one with this name there.
    pub fn show_text_part(&self, shown_in: ScreenText, part: TextPart) {
        self.lock_screen_texts().parts_mut(shown_in).set(part);
    }

    pub fn remove_text_part(&self, shown_in: ScreenText, owner: &str, name: &str) {
        let mut texts = self.lock_screen_texts();
        (texts.parts_mut(shown_in)).remove(|part| part.owner == owner && part.name == name);
    }

    /// Removes everything that a plugin shows in the texts.
    pub fn remove_text_parts_of(&self, owner: &str) {
        let mut texts = self.lock_screen_texts();
        for shown_in in [
            ScreenText::ActionBar,
            ScreenText::BossBar,
            ScreenText::TabListHeader,
            ScreenText::TabListFooter,
        ] {
            (texts.parts_mut(shown_in)).remove(|part| part.owner == owner);
        }
    }

    /// Lets a text that was sent to the action bar stay there until it fades.
    pub(super) fn cover_action_bar(&self) {
        let mut texts = self.lock_screen_texts();
        texts.action_bar.covered_for = ACTION_BAR_TICKS;
        texts.action_bar.refreshed_in = 0;
    }

    /// Sends all changes of a tick at once.
    pub(super) fn tick_screen_texts(&self) {
        let (action_bar, is_tab_list_changed) = {
            let mut texts = self.lock_screen_texts();
            if texts.boss_bar.tick() {
                self.send_shared_boss_bar(&mut texts);
            }
            // Both, one after the other
            let is_changed = texts.header.tick() | texts.footer.tick();
            (texts.action_bar.tick(), is_changed)
        };
        if let Some(text) = action_bar {
            self.send_action_bar(&text);
        }
        if is_tab_list_changed {
            self.send_tab_list_header_footer();
        }
    }

    fn send_shared_boss_bar(&self, texts: &mut ScreenTexts) {
        match (texts.boss_bar.text(GAP), texts.shown_boss_bar) {
            (Some(title), Some(uuid)) => self.update_bossbar_title(&uuid, title),
            (Some(title), None) => {
                let bar = Bossbar::new(title);
                self.send_bossbar(&bar);
                texts.shown_boss_bar = Some(bar.uuid);
            }
            (None, Some(uuid)) => {
                self.remove_bossbar(uuid);
                texts.shown_boss_bar = None;
            }
            (None, None) => {}
        }
    }

    /// Sends the header with the shared lines below it and the footer with those above it.
    pub(super) fn send_tab_list_header_footer(&self) {
        let base = |text: &std::sync::Mutex<TextComponent>| {
            let text = text.lock().unwrap_or_else(PoisonError::into_inner).clone();
            (text != TextComponent::empty()).then_some(text)
        };
        let (header, footer) = (base(&self.tab_list_header), base(&self.tab_list_footer));
        let texts = self.lock_screen_texts();
        let header = join(header.iter().chain(texts.header.visible()), "\n");
        let footer = join(texts.footer.visible().into_iter().chain(&footer), "\n");
        drop(texts);
        self.try_send_client_packet(&CTabList::new(
            &header.unwrap_or_else(TextComponent::empty),
            &footer.unwrap_or_else(TextComponent::empty),
        ));
    }

    fn lock_screen_texts(&self) -> MutexGuard<'_, ScreenTexts> {
        (self.screen_texts.lock()).unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(name: &str, place: i32, ticks: Option<u32>, text: &str) -> TextPart {
        TextPart {
            owner: "test".to_owned(),
            name: name.to_owned(),
            place,
            ticks,
            text: TextComponent::text(text.to_owned()),
        }
    }

    /// The ticks at which something is sent, and what.
    fn sent(bar: &mut ActionBar, ticks: u32) -> Vec<(u32, String)> {
        (0..ticks)
            .filter_map(|tick| Some((tick, bar.tick()?.get_text())))
            .collect()
    }

    #[test]
    fn a_short_part_covers_the_one_that_is_always_there() {
        let mut bar = ActionBar::default();
        assert!(sent(&mut bar, 100).is_empty());
        bar.parts.set(part("time", 5, None, "12:00"));
        bar.parts.set(part("coins", 0, None, "7 coins"));
        let always = "7 coins   12:00".to_owned();
        assert_eq!(
            sent(&mut bar, 61),
            [(0, always.clone()), (30, always.clone()), (60, always)]
        );

        bar.parts.set(part("cooldown", 0, Some(5), "Wait"));
        // Another text for the covered part does not bring it to the front
        bar.parts.set(part("coins", 0, None, "8 coins"));
        let expected = [
            (0, "Wait   12:00".to_owned()),
            (5, "8 coins   12:00".to_owned()),
        ];
        assert_eq!(sent(&mut bar, 30), expected);
    }

    #[test]
    fn a_text_of_someone_else_stays_until_it_fades() {
        let mut bar = ActionBar::default();
        bar.parts.set(part("coins", 0, None, "7 coins"));
        sent(&mut bar, 1);
        bar.covered_for = ACTION_BAR_TICKS;
        bar.parts.set(part("coins", 0, None, "8 coins"));
        assert_eq!(sent(&mut bar, 50), [(40, "8 coins".to_owned())]);

        bar.parts.remove(|_| true);
        assert_eq!(sent(&mut bar, 100), [(0, String::new())]);
    }
}
