//! Messages in the language of each player
//!
//! Put a file for each language into a folder of your project, such as `lang/en_us.toml` and
//! `lang/de_de.toml`. They are named like the [languages of the game](https://minecraft.wiki/w/Language):
//!
//! ```toml
//! [shop]
//! title = "<gold>Shop"
//! bought = "You bought {item} for {price} coins"
//! ```
//!
//! [`languages!`](crate::languages) puts the folder into the plugin file. Load it once in
//! `on_load`, and [`Tell`] finds the language of a player by itself:
//!
//! ```rust,ignore
//! Messages::new(languages!("lang")).load()?;
//!
//! player.tell_success("shop.bought", &[("item", &"Sword"), ("price", &100)]);
//! Menu::new(player.text("shop.title", &[]), 3).open(&player).await;
//! ```
//!
//! A message uses the tags of [`from_mini_message`](TextComponent::from_mini_message). Those in a value do
//! nothing, so a player whose name or answer has some cannot change the message.
//!
//! If a language lacks a message, the player gets the one of the default language, and if that
//! lacks it as well, its key. Somebody with Austrian German gets normal German if there is no
//! Austrian file.
//!
//! # Owners can change them
//!
//! With the permission [`FS_WRITE_DATA`](crate::permissions::FS_WRITE_DATA), the plugin puts the
//! files into the folder `lang` in its data folder. What an owner changes there wins, and they can
//! add languages. An update of the plugin adds its new messages, but does not change the ones that
//! are there. An owner who wants the new text of one deletes its line.
//!
//! # Kinds of messages
//!
//! [`Tell`] has a method for each [`MessageKind`]. The colour and the symbol are messages too, so
//! every language can have its own:
//!
//! ```toml
//! [kind]
//! plain = "{message}"
//! info = "<gray>{message}"
//! success = "<green>✔ {message}"
//! warning = "<yellow>⚠ {message}"
//! error = "<red>✖ {message}"
//! ```
//!
//! These are the ones without a `[kind]` in the file. [`Messages::sound`] changes the sounds
//!
//! # Find missing messages
//!
//! ```rust,ignore
//! #[test]
//! fn every_language_has_every_message() {
//!     assert_eq!(Messages::new(languages!("lang")).missing(), Ok(vec![]));
//! }
//! ```

use std::{
    collections::BTreeMap,
    fmt::Display,
    sync::{Arc, Mutex},
};

use toml_edit::{Document, DocumentMut, Item, Table};

use crate::{
    Player, Result, TextComponent,
    command::CommandSender,
    files,
    host::sounds::{Sound, SoundCategory},
    permissions::{FS_READ_DATA, FS_WRITE_DATA},
    registry::lock,
    runtime,
};

const FOLDER: &str = "lang";
const VOLUME: f32 = 0.3;

static LOADED: Mutex<Option<Arc<Loaded>>> = Mutex::new(None);

/// The name of each language and its file, which [`languages!`](crate::languages) makes
pub type Languages = &'static [(&'static str, &'static str)];

/// What a message is about, which decides on its look and sound
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum MessageKind {
    /// Just the message, without a sound
    Plain,
    Info,
    Success,
    Warning,
    Error,
}

impl MessageKind {
    const fn key(self) -> &'static str {
        match self {
            Self::Plain => "kind.plain",
            Self::Info => "kind.info",
            Self::Success => "kind.success",
            Self::Warning => "kind.warning",
            Self::Error => "kind.error",
        }
    }

    const fn format(self) -> &'static str {
        match self {
            Self::Plain => "{message}",
            Self::Info => "<gray>{message}",
            Self::Success => "<green>✔ {message}",
            Self::Warning => "<yellow>⚠ {message}",
            Self::Error => "<red>✖ {message}",
        }
    }
}

/// The messages of the plugin, see the [module](crate::messages)
#[must_use = "`load` makes the messages available"]
pub struct Messages {
    languages: Languages,
    default: String,
    sounds: BTreeMap<MessageKind, Sound>,
}

impl Messages {
    pub fn new(languages: Languages) -> Self {
        Self {
            languages,
            default: "en_us".into(),
            sounds: BTreeMap::from([
                (MessageKind::Success, Sound::EntityExperienceOrbPickup),
                (MessageKind::Error, Sound::BlockPistonExtend),
            ]),
        }
    }

    /// The language for everybody whose own is not there, and for the console. It is `en_us`
    /// unless this changes it
    pub fn default_language(mut self, language: &str) -> Self {
        self.default = language.to_lowercase();
        self
    }

    /// Sets the sound for a kind of message, or takes it away with `None`
    pub fn sound(mut self, kind: MessageKind, sound: impl Into<Option<Sound>>) -> Self {
        match sound.into() {
            Some(sound) => self.sounds.insert(kind, sound),
            None => self.sounds.remove(&kind),
        };
        self
    }

    /// Makes the messages available everywhere in the plugin. Calling it again reads the files of
    /// the owner again
    ///
    /// # Errors
    ///
    /// If a file cannot be read or has a mistake, with its line, or if there is none for the
    /// default language
    pub fn load(self) -> Result<()> {
        let mut languages = self.parse()?;
        let permissions = runtime::metadata().permissions;
        let has = |name: &str| permissions.iter().any(|permission| permission == name);
        let can_write = has(FS_WRITE_DATA);
        if can_write || has(FS_READ_DATA) {
            for (name, text) in self.languages {
                let file = file(name);
                let Some(own) = files::read(&file)? else {
                    if can_write {
                        files::write(&file, text)?;
                    }
                    continue;
                };
                let mut own = parse(&file, &own)?;
                if let Some(language) = languages.get_mut(&name.to_lowercase()) {
                    if add_missing(language.as_table(), own.as_table_mut()) && can_write {
                        files::write(&file, own.to_string())?;
                    }
                    *language = own;
                }
            }
            for name in files::names(FOLDER)? {
                let Some(language) = name.strip_suffix(".toml") else {
                    continue;
                };
                let language = language.to_lowercase();
                let file = format!("{FOLDER}/{name}");
                if !languages.contains_key(&language)
                    && let Some(text) = files::read(&file)?
                {
                    languages.insert(language, parse(&file, &text)?);
                }
            }
        }
        let loaded = Loaded::new(&languages, self.default, self.sounds)?;
        *lock(&LOADED) = Some(Arc::new(loaded));
        Ok(())
    }

    /// The messages that a language lacks while another one has them, such as `de_de: shop.closed`
    ///
    /// # Errors
    ///
    /// If a file has a mistake
    pub fn missing(&self) -> Result<Vec<String>> {
        let mut languages = BTreeMap::new();
        for (name, document) in self.parse()? {
            languages.insert(name, flatten(document.as_table()));
        }
        let mut missing = Vec::new();
        for (name, messages) in &languages {
            let mut keys: Vec<_> = languages.values().flat_map(BTreeMap::keys).collect();
            keys.sort();
            keys.dedup();
            keys.retain(|key| !messages.contains_key(*key));
            missing.extend(keys.iter().map(|key| format!("{name}: {key}")));
        }
        Ok(missing)
    }

    fn parse(&self) -> Result<BTreeMap<String, DocumentMut>> {
        let languages = self.languages.iter();
        languages
            .map(|(name, text)| Ok((name.to_lowercase(), parse(&file(name), text)?)))
            .collect()
    }
}

fn file(language: &str) -> String {
    format!("{FOLDER}/{language}.toml")
}

fn parse(file: &str, text: &str) -> Result<DocumentMut> {
    let document = Document::parse(text).map_err(|error| {
        let line = files::line(text, error.span().map_or(0, |span| span.start));
        format!("{file}, line {line}: {}", error.message())
    })?;
    find_mistake(document.as_table()).map_or_else(
        || Ok(document.clone().into_mut()),
        |position| {
            let line = files::line(text, position);
            Err(format!(
                "{file}, line {line}: a message has to be a text in quotes"
            ))
        },
    )
}

/// Where something is that is neither a message nor a table with some.
fn find_mistake(table: &Table) -> Option<usize> {
    table.iter().find_map(|(_, item)| match item {
        Item::Table(table) => find_mistake(table),
        item if item.is_str() => None,
        item => Some(item.span().map_or(0, |span| span.start)),
    })
}

/// Copies what the owner does not have, with its comments.
fn add_missing(from: &Table, to: &mut Table) -> bool {
    let mut has_changed = false;
    for (key, item) in from {
        match (item, to.get_mut(key)) {
            (Item::Table(from), Some(Item::Table(to))) => has_changed |= add_missing(from, to),
            (_, Some(_)) => {}
            (item, None) => {
                if let Some(key) = from.key(key) {
                    to.insert_formatted(key, item.clone());
                    has_changed = true;
                }
            }
        }
    }
    has_changed
}

/// The messages by their key, such as `shop.bought`.
fn flatten(table: &Table) -> BTreeMap<String, String> {
    let mut messages = BTreeMap::new();
    for (key, item) in table {
        if let Some(text) = item.as_str() {
            messages.insert(key.to_owned(), text.to_owned());
        } else if let Some(table) = item.as_table() {
            let inner = flatten(table).into_iter();
            messages.extend(inner.map(|(inner, text)| (format!("{key}.{inner}"), text)));
        }
    }
    messages
}

struct Loaded {
    languages: BTreeMap<String, BTreeMap<String, String>>,
    default: String,
    sounds: BTreeMap<MessageKind, Sound>,
}

impl Loaded {
    fn new(
        languages: &BTreeMap<String, DocumentMut>,
        default: String,
        sounds: BTreeMap<MessageKind, Sound>,
    ) -> Result<Self> {
        if !languages.contains_key(&default) {
            return Err(format!(
                "There is no {} for the default language",
                file(&default)
            ));
        }
        let languages = languages.iter();
        let languages = languages.map(|(name, file)| (name.clone(), flatten(file.as_table())));
        Ok(Self {
            languages: languages.collect(),
            default,
            sounds,
        })
    }

    /// The first of these languages that has the message: the one of the player, the same one from
    /// another country, the default one.
    fn find(&self, language: Option<&str>, key: &str) -> Option<&str> {
        let language = language.unwrap_or(&self.default).to_lowercase();
        let same = language.split('_').next().unwrap_or_default();
        let same = self.languages.iter().filter(|(name, _)| {
            let name = name.split('_').next();
            name == Some(same)
        });
        let candidates = self.languages.get(&language).into_iter();
        let candidates = candidates.chain(same.map(|(_, messages)| messages));
        let mut candidates = candidates.chain(self.languages.get(&self.default));
        candidates.find_map(|messages| messages.get(key).map(String::as_str))
    }

    fn format(
        &self,
        language: Option<&str>,
        kind: MessageKind,
        key: &str,
        values: &[(&str, &dyn Display)],
        escape: impl Fn(&str) -> String,
    ) -> String {
        let message = self.find(language, key).map_or_else(
            || escape(key),
            |message| {
                fill(message, |name| {
                    let (_, value) = values.iter().find(|(candidate, _)| *candidate == name)?;
                    Some(escape(&value.to_string()))
                })
            },
        );
        let format = self
            .find(language, kind.key())
            .unwrap_or_else(|| kind.format());
        fill(format, |name| (name == "message").then(|| message.clone()))
    }
}

/// Replaces each `{name}` that has a value.
fn fill(text: &str, value: impl Fn(&str) -> Option<String>) -> String {
    let mut filled = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('{') {
        filled += before;
        let end = after.split_once('}');
        if let Some((value, after)) = end.and_then(|(name, after)| Some((value(name)?, after))) {
            filled += &value;
            rest = after;
        } else {
            filled.push('{');
            rest = after;
        }
    }
    filled + rest
}

/// Sends the [messages](crate::messages) of the plugin
///
/// Each value belongs to a `{name}` in the message
pub trait Tell {
    /// `None` for the default one
    #[doc(hidden)]
    fn language(&self) -> Option<String>;

    #[doc(hidden)]
    fn send(&self, message: TextComponent, sound: Option<Sound>);

    /// The message in the language of the player, for the title of a menu, the name of an item and
    /// everything else that takes a text
    fn text(&self, key: &str, values: &[(&str, &dyn Display)]) -> TextComponent {
        text(self.language().as_deref(), MessageKind::Plain, key, values).0
    }

    /// Sends a message of this kind
    fn tell_kind(&self, kind: MessageKind, key: &str, values: &[(&str, &dyn Display)]) {
        let (message, sound) = text(self.language().as_deref(), kind, key, values);
        self.send(message, sound);
    }

    /// Sends a message
    fn tell(&self, key: &str, values: &[(&str, &dyn Display)]) {
        self.tell_kind(MessageKind::Plain, key, values);
    }

    fn tell_info(&self, key: &str, values: &[(&str, &dyn Display)]) {
        self.tell_kind(MessageKind::Info, key, values);
    }

    fn tell_success(&self, key: &str, values: &[(&str, &dyn Display)]) {
        self.tell_kind(MessageKind::Success, key, values);
    }

    fn tell_warning(&self, key: &str, values: &[(&str, &dyn Display)]) {
        self.tell_kind(MessageKind::Warning, key, values);
    }

    fn tell_error(&self, key: &str, values: &[(&str, &dyn Display)]) {
        self.tell_kind(MessageKind::Error, key, values);
    }
}

fn text(
    language: Option<&str>,
    kind: MessageKind,
    key: &str,
    values: &[(&str, &dyn Display)],
) -> (TextComponent, Option<Sound>) {
    let loaded = lock(&LOADED).clone();
    let Some(loaded) = loaded else {
        return (TextComponent::text(key), None);
    };
    // Most values have nothing to escape, which saves asking the server
    let escape = |value: &str| {
        if value.contains(['<', '\\']) {
            TextComponent::escape_mini_message(value)
        } else {
            value.to_owned()
        }
    };
    let message = loaded.format(language, kind, key, values, escape);
    let sound = loaded.sounds.get(&kind).copied();
    (TextComponent::from_mini_message(&message), sound)
}

impl Tell for Player {
    fn language(&self) -> Option<String> {
        Some(self.get_locale())
    }

    fn send(&self, message: TextComponent, sound: Option<Sound>) {
        self.send_system_message(message, false);
        if let Some(sound) = sound {
            self.play_sound(sound, SoundCategory::Master, VOLUME, 1.0);
        }
    }
}

/// The console gets the default language
impl Tell for CommandSender {
    fn language(&self) -> Option<String> {
        self.as_player().map(|player| player.get_locale())
    }

    fn send(&self, message: TextComponent, sound: Option<Sound>) {
        match self.as_player() {
            Some(player) => player.send(message, sound),
            None => self.send_message(message),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fmt::Display;

    use super::{DocumentMut, Loaded, MessageKind, Messages, add_missing, parse};
    use crate::Result;

    const LANGUAGES: super::Languages = &[
        (
            "en_us",
            "hi = 'Hi {name}!'\n\n# The shop\n[shop]\nbought = '{item} for {price}'\nclosed = 'Closed'\n",
        ),
        (
            "de_de",
            "hi = 'Hallo {name}!'\n[kind]\ninfo = '<blue>{message}'\n",
        ),
    ];

    fn escape(text: &str) -> String {
        text.replace('<', "\\<")
    }

    #[test]
    fn players_get_their_language_or_the_next_best() -> Result<()> {
        let messages = Messages::new(LANGUAGES);
        let loaded = Loaded::new(&messages.parse()?, "en_us".into(), messages.sounds)?;
        let format = |language, kind, key, values: &[(&str, &dyn Display)]| {
            loaded.format(language, kind, key, values, escape)
        };
        let plain = MessageKind::Plain;
        for (language, expected) in [
            (Some("de_de"), "Hallo Steve!"),
            (Some("de_AT"), "Hallo Steve!"),
            (Some("fr_fr"), "Hi Steve!"),
            (None, "Hi Steve!"),
        ] {
            assert_eq!(
                format(language, plain, "hi", &[("name", &"Steve")]),
                expected
            );
        }
        let bought: &[(&str, &dyn Display)] = &[("item", &"<red>{price}"), ("price", &100)];
        // Neither a tag nor a name of another value gets in with a value
        let text = format(Some("de_de"), MessageKind::Info, "shop.bought", bought);
        assert_eq!(text, "<blue>\\<red>{price} for 100");
        assert_eq!(
            format(None, MessageKind::Error, "shop.x", &[]),
            "<red>✖ shop.x"
        );
        assert_eq!(format(None, plain, "hi", &[]), "Hi {name}!");
        Ok(())
    }

    #[test]
    fn missing_messages_are_found() {
        let missing = [
            "de_de: shop.bought",
            "de_de: shop.closed",
            "en_us: kind.info",
        ];
        let expected = Ok(missing.map(Into::into).to_vec());
        assert_eq!(Messages::new(LANGUAGES).missing(), expected);
    }

    #[test]
    fn the_messages_of_the_owner_stay() -> Result<()> {
        let mut own = parse(
            "lang/en_us.toml",
            "# Mine\n[shop]\nclosed = \"Zu\" # later\n",
        )?;
        let new: DocumentMut = parse("lang/en_us.toml", LANGUAGES[0].1)?;
        assert!(add_missing(new.as_table(), own.as_table_mut()));
        let expected = "hi = 'Hi {name}!'\n# Mine\n[shop]\nclosed = \"Zu\" # later\nbought = '{item} for {price}'\n";
        assert_eq!(own.to_string(), expected);
        assert!(!add_missing(new.as_table(), own.as_table_mut()));

        let error = parse("lang/en_us.toml", "[shop]\nclosed = 5\n").err();
        let expected = "lang/en_us.toml, line 2: a message has to be a text in quotes";
        assert_eq!(error.as_deref(), Some(expected));
        Ok(())
    }
}
