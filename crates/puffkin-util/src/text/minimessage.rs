use super::click::ClickEvent;
use super::color::{ARGBColor, Color, NamedColor, RGBColor, hsv_to_rgb};
use super::hover::HoverEvent;
use super::style::Style;
use super::{TextComponent, TextComponentBase, TextContent};

/// Tags nested deeper than this stay plain text, so input cannot exhaust the stack.
const MAX_DEPTH: usize = 128;

/// The shadow opacity `MiniMessage` uses when a `<shadow>` tag names none.
const DEFAULT_SHADOW_ALPHA: f32 = 0.25;

impl TextComponent {
    /// Parses [MiniMessage](https://docs.papermc.io/adventure/minimessage/format/) markup such as
    /// `<gradient:red:blue>Hello <bold>world`.
    ///
    /// Supports colors, decorations, `reset`, `newline`, `gradient`, `rainbow`, `transition`,
    /// `shadow`, `click`, `hover`, `insertion`, `font`, `key` and `lang`. Tags that are unknown or
    /// have invalid arguments stay in the text as written. Escape untrusted text with
    /// [`Self::escape_mini_message`], as tags can also run commands on click.
    #[must_use]
    pub fn from_mini_message(input: &str) -> Self {
        parse(input, 0)
    }

    /// Escapes `input` so that [`Self::from_mini_message`] reads it as plain text.
    #[must_use]
    pub fn escape_mini_message(input: &str) -> String {
        input.replace('\\', "\\\\").replace('<', "\\<")
    }
}

/// Colors that depend on where a character is in the tagged text.
enum ColorEffect {
    Gradient { colors: Vec<RGBColor>, phase: f64 },
    Rainbow { reversed: bool, phase: f64 },
}

/// What an opening tag does.
enum Tag {
    /// Styles the text up to the closing tag.
    Style(Box<Style>),
    /// Colors the text up to the closing tag character by character.
    Effect(ColorEffect),
    /// Stands for content of its own and has no closing tag.
    Insert(TextComponent),
    /// Closes every open tag.
    Reset,
}

struct OpenTag {
    name: String,
    component: TextComponentBase,
    effect: Option<ColorEffect>,
}

fn parse(input: &str, depth: usize) -> TextComponent {
    let mut open = Vec::<OpenTag>::new();
    let mut root = TextComponent::empty().0;
    let mut text = String::new();
    let mut rest = input;

    while let Some(next) = rest.chars().next() {
        if next == '\\'
            && let Some(escaped @ ('<' | '\\')) = rest[1..].chars().next()
        {
            text.push(escaped);
            rest = &rest[2..];
            continue;
        }
        if next == '<'
            && let Some((parts, after)) = split_tag(rest)
            && apply_tag(&parts, &mut open, &mut root, &mut text, depth)
        {
            rest = after;
            continue;
        }
        text.push(next);
        rest = &rest[next.len_utf8()..];
    }

    flush_text(&mut text, &mut open, &mut root);
    while !open.is_empty() {
        close_last(&mut open, &mut root);
    }
    match root.extra.len() {
        // Text without tags, or in just one, needs no parent.
        1 => TextComponent(root.extra.remove(0)),
        _ => TextComponent(root),
    }
}

/// Applies one tag, or returns `false` if it is not one and belongs to the text.
fn apply_tag(
    parts: &[String],
    open: &mut Vec<OpenTag>,
    root: &mut TextComponentBase,
    text: &mut String,
    depth: usize,
) -> bool {
    let Some((name, args)) = parts.split_first() else {
        return false;
    };
    let name = name.to_ascii_lowercase();

    if let Some(closed) = name.strip_prefix('/') {
        let Some(position) = open.iter().rposition(|tag| tag.name == closed) else {
            return false;
        };
        flush_text(text, open, root);
        while open.len() > position {
            close_last(open, root);
        }
        return true;
    }

    let (name, self_closing) = match name.strip_suffix('/') {
        Some(name) if args.is_empty() => (name.to_owned(), true),
        _ => (name, false),
    };
    let (args, self_closing) = match args.split_last() {
        Some((last, others)) if last.ends_with('/') && !last.contains("://") => {
            let mut args = others.to_vec();
            args.push(last[..last.len() - 1].to_owned());
            (args, true)
        }
        _ => (args.to_vec(), self_closing),
    };

    let Some(tag) = resolve_tag(&name, &args, depth + open.len()) else {
        return false;
    };
    if matches!(tag, Tag::Style(_) | Tag::Effect(_)) && depth + open.len() >= MAX_DEPTH {
        return false;
    }
    flush_text(text, open, root);
    let mut component = TextComponent::empty().0;
    let effect = match tag {
        Tag::Style(style) => {
            component.style = style;
            None
        }
        Tag::Effect(effect) => Some(effect),
        Tag::Insert(inserted) => {
            innermost(open, root).extra.push(inserted.0);
            return true;
        }
        Tag::Reset => {
            while !open.is_empty() {
                close_last(open, root);
            }
            return true;
        }
    };
    open.push(OpenTag {
        name,
        component,
        effect,
    });
    if self_closing {
        close_last(open, root);
    }
    true
}

fn innermost<'a>(
    open: &'a mut [OpenTag],
    root: &'a mut TextComponentBase,
) -> &'a mut TextComponentBase {
    open.last_mut().map_or(root, |tag| &mut tag.component)
}

fn flush_text(text: &mut String, open: &mut [OpenTag], root: &mut TextComponentBase) {
    if !text.is_empty() {
        let content = TextComponent::text(std::mem::take(text)).0;
        innermost(open, root).extra.push(content);
    }
}

fn close_last(open: &mut Vec<OpenTag>, root: &mut TextComponentBase) {
    if let Some(mut tag) = open.pop() {
        if let Some(effect) = tag.effect {
            let length = effect_length(&tag.component);
            effect.paint(&mut tag.component, &mut 0, length);
        }
        innermost(open, root).extra.push(tag.component);
    }
}

/// Splits `<name:arg:'quoted arg'>` at the start of `input` into its parts and what follows it.
fn split_tag(input: &str) -> Option<(Vec<String>, &str)> {
    let mut parts = vec![String::new()];
    let mut quote = None;
    let mut chars = input.char_indices().skip(1).peekable();
    while let Some((index, char)) = chars.next() {
        let is_argument = parts.len() > 1;
        let part = parts.last_mut()?;
        match (quote, char) {
            (Some(quoted), '\\')
                if chars
                    .peek()
                    .is_some_and(|&(_, next)| next == quoted || next == '\\') =>
            {
                part.push(chars.next()?.1);
            }
            (Some(quoted), _) if char == quoted => quote = None,
            (None, '\'' | '"') if part.is_empty() && is_argument => quote = Some(char),
            // An unquoted URL such as `https://…` keeps its colon.
            (None, ':')
                if is_argument
                    && matches!(part.as_str(), "http" | "https")
                    && input[index..].starts_with("://") =>
            {
                part.push(char);
            }
            (None, ':') => parts.push(String::new()),
            (None, '>') => return is_tag_name(&parts[0]).then(|| (parts, &input[index + 1..])),
            (None, '<') => return None,
            _ => part.push(char),
        }
    }
    None
}

fn is_tag_name(name: &str) -> bool {
    let name = name.strip_prefix('/').unwrap_or(name);
    let name = name.strip_suffix('/').unwrap_or(name);
    let name = name.strip_prefix(['!', '?', '#']).unwrap_or(name);
    !name.is_empty()
        && name
            .chars()
            .all(|char| char.is_ascii_alphanumeric() || matches!(char, '_' | '-'))
}

fn resolve_tag(name: &str, args: &[String], depth: usize) -> Option<Tag> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    if let Some(style) = resolve_decoration(name, &args) {
        return Some(Tag::Style(Box::new(style)));
    }
    let style = |style: Style| Some(Tag::Style(Box::new(style)));
    let nested = |text: &str| parse(text, depth + 1);
    let translation = |key: &str, fallback: Option<&str>, with: &[&str]| {
        Tag::Insert(TextComponent(TextComponentBase {
            content: Box::new(TextContent::Translate {
                translate: key.to_owned().into(),
                bedrock_translate: None,
                fallback: fallback.map(|text| text.to_owned().into()),
                with: with.iter().map(|text| nested(text).0).collect(),
            }),
            style: Box::default(),
            extra: Vec::new(),
        }))
    };

    match (name, args.as_slice()) {
        ("reset", []) => Some(Tag::Reset),
        ("newline" | "br", []) => Some(Tag::Insert(TextComponent::text("\n"))),
        ("color" | "colour" | "c", [color]) => style(Style::default().color(parse_color(color)?)),
        ("shadow", [color, alpha @ ..]) => style(Style {
            shadow_color: Some(parse_shadow(color, alpha)?),
            ..Style::default()
        }),
        ("!shadow", []) => style(Style {
            shadow_color: Some(ARGBColor::new(0, 0, 0, 0)),
            ..Style::default()
        }),
        ("click", [action, value @ ..]) if !value.is_empty() => style(Style {
            click_event: Some(parse_click(action, value.join(":"))?),
            ..Style::default()
        }),
        ("hover", [action, value @ ..]) if !value.is_empty() => style(Style {
            hover_event: Some(parse_hover(action, value, &nested)?),
            ..Style::default()
        }),
        ("insertion" | "insert", [text]) => style(Style {
            insertion: Some((*text).to_owned()),
            ..Style::default()
        }),
        ("font", [_, ..]) => style(Style {
            font: Some(args.join(":")),
            ..Style::default()
        }),
        ("key", [key]) => Some(Tag::Insert(TextComponent::keybind((*key).to_owned()))),
        ("lang" | "tr" | "translate", [key, with @ ..]) => Some(translation(key, None, with)),
        ("lang_or" | "tr_or" | "translate_or", [key, fallback, with @ ..]) => {
            Some(translation(key, Some(fallback), with))
        }
        ("gradient", _) => parse_gradient(&args).map(Tag::Effect),
        ("rainbow", _) => parse_rainbow(&args).map(Tag::Effect),
        ("transition", _) => {
            let (colors, phase) = parse_color_stops(&args)?;
            style(Style::default().color(Color::Rgb(transition(&colors, phase))))
        }
        (_, []) => style(Style::default().color(parse_color(name)?)),
        _ => None,
    }
}

fn resolve_decoration(name: &str, args: &[&str]) -> Option<Style> {
    let (name, enabled) = match (name.strip_prefix('!'), args) {
        (Some(name), []) => (name, false),
        (None, [] | ["true"]) => (name, true),
        (None, ["false"]) => (name, false),
        _ => return None,
    };
    let mut style = Style::default();
    let decoration = match name {
        "bold" | "b" => &mut style.bold,
        "italic" | "i" | "em" => &mut style.italic,
        "underlined" | "u" => &mut style.underlined,
        "strikethrough" | "st" => &mut style.strikethrough,
        "obfuscated" | "obf" => &mut style.obfuscated,
        _ => return None,
    };
    *decoration = Some(enabled);
    Some(style)
}

fn parse_color(color: &str) -> Option<Color> {
    if let Some(hex) = color.strip_prefix('#') {
        return hex.is_ascii().then(|| Color::from_hex_str(hex)).flatten();
    }
    let name = match color {
        "grey" => "gray",
        "dark_grey" => "dark_gray",
        name => name,
    };
    NamedColor::try_from(name).ok().map(Color::Named)
}

fn parse_rgb(color: &str) -> Option<RGBColor> {
    match parse_color(color)? {
        Color::Rgb(rgb) => Some(rgb),
        Color::Named(named) => Some(named.to_rgb()),
        Color::Reset => None,
    }
}

fn parse_shadow(color: &str, alpha: &[&str]) -> Option<ARGBColor> {
    // `#RRGGBBAA` carries the opacity itself.
    if let (Some(hex), []) = (color.strip_prefix('#'), alpha)
        && hex.len() == 8
        && hex.is_ascii()
    {
        let rgba = u32::from_str_radix(hex, 16).ok()?;
        return Some(ARGBColor::from_argb_u32(rgba.rotate_right(8)));
    }
    let alpha: f32 = match alpha {
        [] => DEFAULT_SHADOW_ALPHA,
        [alpha] => alpha.parse().ok()?,
        _ => return None,
    };
    let rgb = parse_rgb(color)?;
    let alpha = (alpha.clamp(0.0, 1.0) * 255.0) as u8;
    Some(ARGBColor::new(alpha, rgb.red, rgb.green, rgb.blue))
}

fn parse_click(action: &str, value: String) -> Option<ClickEvent> {
    Some(match action {
        "open_url" => ClickEvent::OpenUrl { url: value.into() },
        "run_command" => ClickEvent::RunCommand {
            command: value.into(),
        },
        "suggest_command" => ClickEvent::SuggestCommand {
            command: value.into(),
        },
        "change_page" => ClickEvent::ChangePage {
            page: value.parse().ok()?,
        },
        "copy_to_clipboard" => ClickEvent::CopyToClipboard {
            value: value.into(),
        },
        _ => return None,
    })
}

fn parse_hover(
    action: &str,
    value: &[&str],
    nested: &impl Fn(&str) -> TextComponent,
) -> Option<HoverEvent> {
    match action {
        "show_text" => Some(HoverEvent::show_text(nested(&value.join(":")))),
        "show_item" => {
            let (id, count) = split_id(value)?;
            let count = match count {
                [] => None,
                [count] => Some(count.parse().ok()?),
                _ => return None,
            };
            Some(HoverEvent::ShowItem {
                id: id.into(),
                count,
                components: None,
            })
        }
        "show_entity" => {
            let (id, rest) = split_id(value)?;
            let (uuid, name) = rest.split_first()?;
            let name = (!name.is_empty()).then(|| nested(&name.join(":")));
            uuid::Uuid::parse_str(uuid).ok()?;
            Some(HoverEvent::show_entity((*uuid).to_owned(), id, name))
        }
        _ => None,
    }
}

/// Takes `namespace:path` or `path` off the front of tag arguments, which are split at `:`.
fn split_id<'a, 'b>(args: &'a [&'b str]) -> Option<(String, &'a [&'b str])> {
    match args {
        ["minecraft", path, rest @ ..] => Some((format!("minecraft:{path}"), rest)),
        [id, rest @ ..] if id.contains(':') => Some(((*id).to_owned(), rest)),
        [path, rest @ ..] => Some((format!("minecraft:{path}"), rest)),
        [] => None,
    }
}

/// Reads `color:color…[:phase]`, with white to black for no colors.
fn parse_color_stops(args: &[&str]) -> Option<(Vec<RGBColor>, f64)> {
    let (colors, phase) = match args.split_last() {
        Some((last, colors)) if parse_color(last).is_none() => {
            let phase: f64 = last.parse().ok()?;
            if !(-1.0..=1.0).contains(&phase) {
                return None;
            }
            (colors, phase)
        }
        _ => (args, 0.0),
    };
    let mut colors = colors
        .iter()
        .map(|color| parse_rgb(color))
        .collect::<Option<Vec<_>>>()?;
    match colors.len() {
        0 => colors.extend([NamedColor::White.to_rgb(), NamedColor::Black.to_rgb()]),
        1 => return None,
        _ => {}
    }
    if phase < 0.0 {
        colors.reverse();
        return Some((colors, phase + 1.0));
    }
    Some((colors, phase))
}

fn parse_gradient(args: &[&str]) -> Option<ColorEffect> {
    let (colors, phase) = parse_color_stops(args)?;
    Some(ColorEffect::Gradient { colors, phase })
}

fn parse_rainbow(args: &[&str]) -> Option<ColorEffect> {
    let argument = match args {
        [] => "",
        [argument] => argument,
        _ => return None,
    };
    let (reversed, phase) = argument
        .strip_prefix('!')
        .map_or((false, argument), |phase| (true, phase));
    let phase = if phase.is_empty() {
        0.0
    } else {
        f64::from(phase.parse::<i32>().ok()?) / 10.0
    };
    Some(ColorEffect::Rainbow { reversed, phase })
}

/// The one color a `<transition>` has at `phase`, from 0 to 1 along `colors`.
fn transition(colors: &[RGBColor], phase: f64) -> RGBColor {
    let steps = (colors.len() - 1) as f64;
    color_between(colors, phase * steps)
}

/// The color at `position`, where whole numbers are the entries of `colors`, which repeat.
fn color_between(colors: &[RGBColor], position: f64) -> RGBColor {
    let low = position.floor();
    let blend = position - low;
    let (from, to) = (
        colors[low as usize % colors.len()],
        colors[position.ceil() as usize % colors.len()],
    );
    let channel = |from: u8, to: u8| {
        (f64::from(to) - f64::from(from))
            .mul_add(blend, f64::from(from))
            .round() as u8
    };
    RGBColor::new(
        channel(from.red, to.red),
        channel(from.green, to.green),
        channel(from.blue, to.blue),
    )
}

/// How many places of a color effect the component takes: one per character, or one if the client
/// fills in the text.
fn effect_length(component: &TextComponentBase) -> usize {
    let own = match &*component.content {
        TextContent::Text { text } => text.chars().count(),
        _ => 1,
    };
    own + component.extra.iter().map(effect_length).sum::<usize>()
}

impl ColorEffect {
    fn color_at(&self, index: usize, length: usize) -> RGBColor {
        match self {
            Self::Gradient { colors, phase } => {
                let steps = (colors.len() - 1) as f64;
                let progress = if length > 1 {
                    index as f64 / (length - 1) as f64
                } else {
                    0.0
                };
                color_between(colors, (progress + phase) * steps)
            }
            Self::Rainbow { reversed, phase } => {
                let index = if *reversed { length - 1 - index } else { index };
                let hue = (index as f64 / length as f64 + phase).rem_euclid(1.0);
                let (red, green, blue) = hsv_to_rgb((hue * 360.0) as f32, 1.0, 1.0);
                RGBColor::new(red, green, blue)
            }
        }
    }

    /// Colors `component` from place `index` on. Parts with a color of their own keep it.
    fn paint(&self, component: &mut TextComponentBase, index: &mut usize, length: usize) {
        if component.style.color.is_some() {
            *index += effect_length(component);
            return;
        }
        let mut painted = Vec::new();
        if let TextContent::Text { text } = &mut *component.content {
            for char in std::mem::take(text).chars() {
                let color = self.color_at(*index, length);
                painted.push(TextComponent::text(char.to_string()).color_rgb(color).0);
                *index += 1;
            }
        } else {
            component.style.color = Some(Color::Rgb(self.color_at(*index, length)));
            *index += 1;
        }
        for child in &mut component.extra {
            self.paint(child, index, length);
        }
        painted.append(&mut component.extra);
        component.extra = painted;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every piece of text with the style it is shown in.
    fn runs(input: &str) -> Vec<(String, Style)> {
        fn collect(
            component: &TextComponentBase,
            inherited: &Style,
            runs: &mut Vec<(String, Style)>,
        ) {
            let own = (*component.style).clone();
            let style = Style {
                color: own.color.or(inherited.color),
                bold: own.bold.or(inherited.bold),
                italic: own.italic.or(inherited.italic),
                click_event: own.click_event.or_else(|| inherited.click_event.clone()),
                hover_event: own.hover_event.or_else(|| inherited.hover_event.clone()),
                ..own
            };
            if let TextContent::Text { text } = &*component.content
                && !text.is_empty()
            {
                runs.push((text.to_string(), style.clone()));
            }
            for child in &component.extra {
                collect(child, &style, runs);
            }
        }
        let mut result = Vec::new();
        collect(
            &TextComponent::from_mini_message(input).0,
            &Style::default(),
            &mut result,
        );
        result
    }

    fn plain(input: &str) -> String {
        TextComponent::from_mini_message(input).get_text()
    }

    fn colors(input: &str) -> Vec<String> {
        runs(input)
            .into_iter()
            .map(|(_, style)| match style.color {
                Some(Color::Rgb(rgb)) => {
                    format!("{:02x}{:02x}{:02x}", rgb.red, rgb.green, rgb.blue)
                }
                Some(Color::Named(named)) => named.name().to_string(),
                _ => String::new(),
            })
            .collect()
    }

    #[test]
    fn tags_nest_and_close() {
        let runs = runs("a<red>b<b>c</red>d");
        let shown: Vec<_> = runs
            .iter()
            .map(|(text, style)| (text.as_str(), style.color, style.bold))
            .collect();
        let red = Some(Color::Named(NamedColor::Red));
        assert_eq!(
            shown,
            [
                ("a", None, None),
                ("b", red, None),
                ("c", red, Some(true)),
                ("d", None, None),
            ]
        );
    }

    #[test]
    fn colors_can_be_named_or_hex() {
        assert_eq!(colors("<#ff5500>a"), ["ff5500"]);
        assert_eq!(colors("<color:#FF5500>a"), ["ff5500"]);
        assert_eq!(colors("<c:dark_grey>a"), ["dark_gray"]);
        assert_eq!(colors("<GOLD>a<reset>b"), ["gold", ""]);
    }

    #[test]
    fn text_that_is_no_tag_stays() {
        for input in [
            "1 < 2 > 0",
            "<unknown>x</unknown>",
            "<#12345>x",
            "<#ääü>x",
            "<color:nope>x",
            "</red>x",
            "<click:run_command>x",
            "<red",
            "<>",
            "C:\\dir",
        ] {
            assert_eq!(plain(input), input);
        }
    }

    #[test]
    fn text_without_tags_is_one_component() {
        let parsed = TextComponent::from_mini_message("§aA Puffkin server\nJoin us");
        assert_eq!(parsed, TextComponent::text("§aA Puffkin server\nJoin us"));
    }

    #[test]
    fn escaped_text_is_plain() {
        assert_eq!(plain("\\<red>x"), "<red>x");
        for input in ["<red>x", "\\<red>x", "\\", "<click:run_command:/op me>hi"] {
            let escaped = TextComponent::escape_mini_message(input);
            assert_eq!(plain(&escaped), input);
            assert_eq!(runs(&escaped).len(), 1);
        }
    }

    #[test]
    fn events_take_quoted_and_plain_arguments() {
        let click = |input: &str| runs(input)[0].1.click_event.clone();
        assert_eq!(
            click("<click:open_url:https://example.com/a>x"),
            Some(ClickEvent::OpenUrl {
                url: "https://example.com/a".into()
            })
        );
        assert_eq!(
            click("<click:run_command:'/say it\\'s a > b'>x"),
            Some(ClickEvent::RunCommand {
                command: "/say it's a > b".into()
            })
        );
        let hovered = runs("<hover:show_text:'<red>tip: \"y\"'>x");
        assert_eq!(hovered[0].0, "x");
        let Some(HoverEvent::ShowText { value }) = &hovered[0].1.hover_event else {
            panic!("no hover text");
        };
        assert_eq!(
            value[0].clone().get_text(crate::translation::Locale::EnUs),
            "tip: \"y\""
        );
    }

    #[test]
    fn gradients_run_over_nested_text() {
        assert_eq!(
            colors("<gradient:#000000:#0000ff>a<b>b</b>c</gradient>d"),
            ["000000", "000080", "0000ff", ""]
        );
        // Text with its own color still takes its place.
        assert_eq!(
            colors("<gradient:#000000:#0000ff>a<red>b</red>c"),
            ["000000", "red", "0000ff"]
        );
        let clickable = runs("<gradient:red:blue><click:copy_to_clipboard:x>ab");
        assert!(
            clickable
                .iter()
                .all(|(_, style)| style.click_event.is_some())
        );
    }

    #[test]
    fn rainbow_and_transition() {
        assert_eq!(colors("<rainbow>abc"), ["ff0000", "00ff00", "0000ff"]);
        assert_eq!(colors("<rainbow:!>abc"), ["0000ff", "00ff00", "ff0000"]);
        assert_eq!(colors("<transition:#000000:#ffffff:0.5>x"), ["808080"]);
    }

    #[test]
    fn deep_nesting_is_bounded() {
        let component = TextComponent::from_mini_message(&"<b>".repeat(100_000));
        let mut depth = 0;
        let mut current = &component.0;
        while let Some(child) = current.extra.last() {
            depth += 1;
            current = child;
        }
        assert!(depth <= MAX_DEPTH + 1);
    }
}
