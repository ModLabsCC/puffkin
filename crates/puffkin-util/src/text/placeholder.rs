//! Placeholders like `%shop_balance%` in texts.

use std::borrow::Cow;

use super::click::ClickEvent;
use super::hover::HoverEvent;
use super::{TextComponent, TextComponentBase, TextContent};
use crate::translation::Locale;

/// How long the name between the two `%` may get, in bytes.
pub const MAX_PLACEHOLDER_LENGTH: usize = 128;

/// Whether a text can name a placeholder like this between two `%`.
#[must_use]
pub fn is_placeholder_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_PLACEHOLDER_LENGTH
        && !name.contains(|c: char| c == '%' || c.is_whitespace())
}

impl TextComponent {
    /// Replaces every `%name%` for which `value` returns something, and leaves the others as
    /// they are. Returns whether it replaced any.
    ///
    /// A value takes over the style around it. Placeholders inside of a value stay as they are
    /// written, also if the result is filled again. Click events and insertions get the value as
    /// plain text.
    pub fn fill_placeholders(&mut self, value: &mut dyn FnMut(&str) -> Option<Self>) -> bool {
        fill(&mut self.0, value)
    }

    /// Like [`Self::fill_placeholders`], but only for what is inserted into translated messages.
    /// The messages of the game have their names there, and chat has what players write elsewhere.
    pub fn fill_inserted_placeholders(
        &mut self,
        value: &mut dyn FnMut(&str) -> Option<Self>,
    ) -> bool {
        fill_inserted(&mut self.0, value)
    }

    /// Keeps the placeholders in this text from being filled in. It looks the same as before.
    #[must_use]
    pub fn escape_placeholders(mut self) -> Self {
        visit(&mut self.0, &mut |component| {
            let TextContent::Text { text } = &mut *component.content else {
                return;
            };
            if split(text, &mut |_| Some(Self::empty())).is_none() {
                return;
            }
            // A placeholder never goes over more than one component.
            let parts = text.split_inclusive('%');
            let parts = parts.map(|part| Self::text(part.to_owned()).0);
            component.extra.splice(0..0, parts);
            *text = Cow::Borrowed("");
        });
        self
    }
}

type Values<'a> = dyn FnMut(&str) -> Option<TextComponent> + 'a;

fn fill(component: &mut TextComponentBase, value: &mut Values) -> bool {
    let mut filled = false;
    visit(component, &mut |component| {
        filled |= fill_style(component, value);
        if let TextContent::Text { text } = &mut *component.content
            && let Some(parts) = split(text, value)
        {
            let parts = parts.into_iter().map(|part| match part {
                Part::Text(text) => TextComponent::text(text.to_owned()).0,
                Part::Value(value) => value.escape_placeholders().0,
            });
            component.extra.splice(0..0, parts);
            *text = Cow::Borrowed("");
            filled = true;
        }
    });
    filled
}

fn fill_inserted(component: &mut TextComponentBase, value: &mut Values) -> bool {
    let mut filled = false;
    for child in &mut component.extra {
        filled |= fill_inserted(child, value);
    }
    if let TextContent::Translate { with, .. } = &mut *component.content {
        for argument in with {
            filled |= fill(argument, value);
        }
    }
    filled
}

/// Calls `change` for a component and all that are in it, the inner ones first. So it does not
/// reach what `change` adds.
pub(super) fn visit(
    component: &mut TextComponentBase,
    change: &mut dyn FnMut(&mut TextComponentBase),
) {
    for child in &mut component.extra {
        visit(child, change);
    }
    match &mut component.style.hover_event {
        Some(
            HoverEvent::ShowText { value: texts }
            | HoverEvent::ShowEntity {
                name: Some(texts), ..
            },
        ) => {
            for text in texts {
                visit(text, change);
            }
        }
        Some(HoverEvent::ShowItem {
            components: Some(components),
            ..
        }) => components.change_texts(&mut |text| visit(text, change)),
        _ => {}
    }
    match &mut *component.content {
        TextContent::Translate { with, .. } | TextContent::Custom { with, .. } => {
            for argument in with {
                visit(argument, change);
            }
        }
        TextContent::EntityNames {
            separator: Some(part),
            ..
        }
        | TextContent::Nbt {
            separator: Some(part),
            ..
        }
        | TextContent::AtlasSprite {
            fallback: Some(part),
            ..
        } => visit(part, change),
        TextContent::Text { .. }
        | TextContent::EntityNames { .. }
        | TextContent::Nbt { .. }
        | TextContent::AtlasSprite { .. }
        | TextContent::Keybind { .. }
        | TextContent::Score { .. }
        | TextContent::PlayerSprite { .. } => {}
    }
    change(component);
}

fn fill_style(component: &mut TextComponentBase, value: &mut Values) -> bool {
    let style = &mut *component.style;
    let click = match &mut style.click_event {
        Some(
            ClickEvent::OpenUrl { url: text }
            | ClickEvent::RunCommand { command: text }
            | ClickEvent::SuggestCommand { command: text }
            | ClickEvent::CopyToClipboard { value: text },
        ) => fill_plain(text, value).map(|new| *text = Cow::Owned(new)),
        _ => None,
    };
    let insertion = style.insertion.as_mut().and_then(|insertion| {
        let new = fill_plain(insertion, value)?;
        *insertion = new;
        Some(())
    });
    click.is_some() || insertion.is_some()
}

/// Fills in the placeholders of a text without styles. None if nothing was replaced.
fn fill_plain(text: &str, value: &mut Values) -> Option<String> {
    let parts = split(text, value)?.into_iter().map(|part| match part {
        Part::Text(text) => Cow::Borrowed(text),
        Part::Value(value) => Cow::Owned(value.get_text()),
    });
    Some(parts.collect())
}

/// Fills in the placeholders of a text for Bedrock clients, which has its styles as codes. The
/// text after a value looks as before. None if nothing was replaced.
pub fn fill_bedrock(
    text: &str,
    value: &mut dyn FnMut(&str) -> Option<TextComponent>,
    locale: Locale,
) -> Option<String> {
    let mut filled = String::with_capacity(text.len());
    for part in split(text, value)? {
        match part {
            Part::Text(text) => filled.push_str(text),
            Part::Value(value) => {
                let value = value.0.to_bedrock_legacy(locale);
                let codes = value.contains('§').then(|| style_codes(&filled));
                filled.push_str(&value);
                if let Some(codes) = codes {
                    filled.push_str("§r");
                    filled.push_str(&codes);
                }
            }
        }
    }
    Some(filled)
}

/// The codes that style what comes after `text`.
fn style_codes(text: &str) -> String {
    let since_reset = text.rsplit("§r").next().unwrap_or(text);
    let mut codes = Vec::new();
    for code in since_reset.split('§').skip(1) {
        if let Some(code) = code.chars().next() {
            codes.retain(|known| *known != code);
            codes.push(code);
        }
    }
    codes.into_iter().flat_map(|code| ['§', code]).collect()
}

/// Whether an escaped placeholder would be one again if `next` came right after `text`.
pub(super) fn joins_placeholder(text: &str, next: &str) -> bool {
    text.ends_with('%')
        && next
            .split_once('%')
            .is_some_and(|(name, _)| is_placeholder_name(name))
}

enum Part<'a> {
    Text(&'a str),
    Value(TextComponent),
}

/// The values in `text` and what is between them. None if there are no values.
fn split<'a>(text: &'a str, value: &mut Values) -> Option<Vec<Part<'a>>> {
    let mut parts = Vec::new();
    // Where the text that isn't in `parts` yet starts, and where the next `%` may be.
    let (mut rest, mut from) = (0, 0);
    while let Some(start) = find_percent(text, from)
        && let Some(end) = find_percent(text, start + 1)
    {
        let name = &text[start + 1..end];
        let Some(value) = is_placeholder_name(name).then(|| value(name)).flatten() else {
            // The second `%` may still start a placeholder, as in `50% of %shop_name%`.
            from = end;
            continue;
        };
        if rest < start {
            parts.push(Part::Text(&text[rest..start]));
        }
        parts.push(Part::Value(value));
        (rest, from) = (end + 1, end + 1);
    }
    if parts.is_empty() {
        return None;
    }
    if rest < text.len() {
        parts.push(Part::Text(&text[rest..]));
    }
    Some(parts)
}

fn find_percent(text: &str, from: usize) -> Option<usize> {
    text[from..].find('%').map(|position| from + position)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::color::NamedColor;

    fn filled(mut text: TextComponent) -> TextComponent {
        text.fill_placeholders(&mut |name| match name {
            "player_name" => Some(TextComponent::text("Alex").color_named(NamedColor::Gold)),
            "test_nested" => Some(TextComponent::text("%player_name%")),
            _ => None,
        });
        text
    }

    #[test]
    fn known_names_are_replaced_and_the_rest_stays() {
        for (text, expected) in [
            ("Hi %player_name%!", "Hi Alex!"),
            ("%player_name%%player_name%", "AlexAlex"),
            ("50% off for %player_name%", "50% off for Alex"),
            ("100%%player_name%", "100%Alex"),
            ("%no_one%player_name%", "%no_oneAlex"),
            ("%player_name%player_name%", "Alexplayer_name%"),
            ("ä%player_name%ö%", "äAlexö%"),
            ("%% %player name% %", "%% %player name% %"),
            ("%test_nested%", "%player_name%"),
        ] {
            assert_eq!(filled(TextComponent::text(text)).get_text(), expected);
        }
    }

    #[test]
    fn bedrock_texts_keep_their_style_after_a_value() {
        let mut value = |name: &str| match name {
            "player_name" => Some(TextComponent::text("Alex")),
            "rank" => Some(TextComponent::text("Admin").color_named(NamedColor::Gold)),
            _ => None,
        };
        for (text, expected) in [
            ("§a%player_name%!", Some("§aAlex!")),
            (
                "§c§r§a§l%rank%§a!%rank%",
                Some("§c§r§a§l§6Admin§r§a§l§a!§6Admin§r§l§a"),
            ),
            ("%rank% %player_name%", Some("§6Admin§r Alex")),
            ("§a50% of %nothing%", None),
        ] {
            let filled = fill_bedrock(text, &mut value, Locale::EnUs);
            assert_eq!(filled.as_deref(), expected);
        }
    }

    #[test]
    fn escaped_texts_stay_as_they_are_on_bedrock() {
        let typed = TextComponent::text("50% for %player_name%").escape_placeholders();
        let texts = [
            typed.0.to_bedrock_string(),
            typed.0.to_bedrock_legacy(Locale::EnUs),
        ];
        for text in texts {
            assert_eq!(text.replace("§r", ""), "50% for %player_name%");
            let mut value = |name: &str| (name == "player_name").then(TextComponent::empty);
            assert_eq!(fill_bedrock(&text, &mut value, Locale::EnUs), None);
        }
    }

    #[test]
    fn values_come_before_the_children_and_keep_their_style() {
        let text = TextComponent::text("Hi %player_name%")
            .bold()
            .add_child(TextComponent::text("!"));
        let expected = TextComponent::text("")
            .bold()
            .add_child(TextComponent::text("Hi "))
            .add_child(TextComponent::text("Alex").color_named(NamedColor::Gold))
            .add_child(TextComponent::text("!"));
        assert_eq!(filled(text), expected);
    }

    #[test]
    fn every_text_of_a_component_is_filled() {
        let json = |name: &str| {
            format!(
                r#"[{{"translate":"a.b","with":["{name}"],
                "hover_event":{{"action":"show_text","value":{{"translate":"c.d","with":["{name}"]}}}},
                "click_event":{{"action":"suggest_command","command":"/msg {name} "}},
                "insertion":"{name}"}},{{"selector":"@a","separator":"{name}"}},
                {{"text":"","hover_event":{{"action":"show_item","id":"stone","components":
                {{"minecraft:custom_name":"{name}","minecraft:lore":["{name}"]}}}}}}]"#
            )
        };
        let text = filled(serde_json::from_str(&json("%player_name%")).unwrap());
        let left = serde_json::to_string(&text).unwrap();
        assert!(!left.contains('%'), "{left}");
        assert_eq!(left.matches("Alex").count(), 7, "{left}");
    }

    #[test]
    fn escaped_texts_and_values_are_never_filled() {
        for text in [
            "%player_name%",
            "a%player_name%player_name%b",
            "%player_name",
        ] {
            let escaped = TextComponent::text(text).bold().escape_placeholders();
            assert_eq!(escaped.clone().get_text(), text);
            assert_eq!(filled(escaped.clone()), escaped);
        }
        let once = filled(TextComponent::text("%test_nested%"));
        assert_eq!(filled(once).get_text(), "%player_name%");
        let plain = TextComponent::text("50% or 60 %");
        assert_eq!(plain.clone().escape_placeholders(), plain);
    }

    #[test]
    fn messages_are_filled_where_names_are_inserted() {
        let json = r#"["%player_name%",{"translate":"a.b","with":["%player_name%"]}]"#;
        let mut text: TextComponent = serde_json::from_str(json).unwrap();
        let mut name = |_: &str| Some(TextComponent::text("Alex"));
        assert!(text.fill_inserted_placeholders(&mut name));
        let left = serde_json::to_string(&text).unwrap();
        assert_eq!(left.matches("%player_name%").count(), 1, "{left}");
        assert_eq!(left.matches("Alex").count(), 1, "{left}");
    }

    #[test]
    fn long_names_are_no_placeholders() {
        let mut asked = Vec::new();
        let name = "a".repeat(MAX_PLACEHOLDER_LENGTH);
        TextComponent::text(format!("%{name}% %{name}a%")).fill_placeholders(&mut |name| {
            asked.push(name.to_owned());
            None
        });
        assert_eq!(asked, [name]);
    }
}
