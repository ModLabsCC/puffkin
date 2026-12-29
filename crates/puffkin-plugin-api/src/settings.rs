//! Settings that owners change in a file
//!
//! ```rust,ignore
//! /// Everything about the shop
//! #[derive(Settings)]
//! struct ShopSettings {
//!     /// How many coins a new player gets
//!     #[default(100)]
//!     start_coins: u32,
//!     /// The worlds with a shop
//!     #[default(["world"])]
//!     worlds: Vec<String>,
//!     prices: Prices,
//! }
//!
//! #[derive(Settings)]
//! struct Prices {
//!     #[default(12.5)]
//!     sword: f64,
//! }
//!
//! let settings: ShopSettings = context.load_settings()?;
//! ```
//!
//! On the first start, this writes `plugins/data/<name>/settings.toml`:
//!
//! ```toml
//! # Everything about the shop
//!
//! # How many coins a new player gets
//! start_coins = 100
//!
//! # The worlds with a shop
//! worlds = ["world"]
//!
//! [prices]
//! sword = 12.5
//! ```
//!
//! From then on the file belongs to the owner. If an update of the plugin brings a new setting, it
//! is added with its default and its comment, and the rest stays as it is.
//!
//! # Mistakes
//!
//! If the owner makes a mistake, [`load_settings`](Context::load_settings) returns an error that
//! says in which line it is, and leaves the file alone. With the `?`, the plugin does not load and
//! the server logs the message. A setting that does not exist only logs a warning.
//!
//! # What can be a setting
//!
//! `bool`, numbers, `String`, a `Vec` or a `BTreeMap<String, _>` of settings, and other types that
//! derive [`Settings`](macro@crate::Settings). An enum without fields does so as well. Its values
//! are the names of its variants, so `VeryHard` is `very_hard`:
//!
//! ```rust,ignore
//! #[derive(Default, Settings)]
//! enum Mode {
//!     #[default]
//!     Easy,
//!     VeryHard,
//! }
//! ```
//!
//! Without `#[default(...)]`, a setting starts with its [`Default`]. The derive implements it for a
//! struct.
//!
//! # More than one file
//!
//! `#[settings(file = "arenas.toml")]` on a struct puts it into a file of its own. It needs the
//! permission [`FS_WRITE_DATA`](crate::permissions::FS_WRITE_DATA) like every file. For data that
//! only the plugin changes, see [`files`](crate::files)

use std::collections::BTreeMap;

use toml_edit::{Array, ArrayOfTables, Document, DocumentMut, Table, TableLike};

#[doc(hidden)]
pub use toml_edit::{Item, value};

use crate::{
    Context, Result, files,
    logging::{LogLevel, log},
};

impl Context {
    /// Reads the settings of the plugin, see [`settings`](crate::settings)
    ///
    /// # Errors
    ///
    /// If the file cannot be read or has a mistake
    pub fn load_settings<S: Settings>(&self) -> Result<S> {
        S::load()
    }
}

/// A file with settings, see the [module](crate::settings)
///
/// Only the [derive](macro@crate::Settings) implements it
pub trait Settings: Setting + Default {
    #[doc(hidden)]
    const FILE: &'static str;
    #[doc(hidden)]
    const COMMENT: &'static str;

    /// Reads the file again, and writes what is missing there
    ///
    /// # Errors
    ///
    /// If the file cannot be read or has a mistake
    fn load() -> Result<Self> {
        let Some(text) = files::read(Self::FILE)? else {
            let settings = Self::default();
            files::write(Self::FILE, settings.new_file())?;
            return Ok(settings);
        };
        let mut reader = Reader::new(Self::FILE, &text);
        let parsed = parse::<Self>(&mut reader);
        for warning in &reader.warnings {
            log(LogLevel::Warn, warning);
        }
        let (settings, mut document) = parsed?;
        let mut writer = Writer::new(false);
        settings.update(document.as_item_mut(), &mut writer);
        if writer.has_changed {
            files::write(Self::FILE, document.to_string())?;
        }
        Ok(settings)
    }

    /// Writes settings that the plugin changed itself. Everything else in the file stays
    ///
    /// # Errors
    ///
    /// If the file cannot be written, or if the owner made a mistake there by now
    fn save(&self) -> Result<()> {
        let Some(text) = files::read(Self::FILE)? else {
            return files::write(Self::FILE, self.new_file());
        };
        let (_, mut document) = parse::<Self>(&mut Reader::new(Self::FILE, &text))?;
        let mut writer = Writer::new(true);
        self.update(document.as_item_mut(), &mut writer);
        if writer.has_changed {
            files::write(Self::FILE, document.to_string())?;
        }
        Ok(())
    }

    #[doc(hidden)]
    fn new_file(&self) -> String {
        let mut document = DocumentMut::new();
        self.update(document.as_item_mut(), &mut Writer::new(true));
        let comment = comment(Self::COMMENT);
        let gap = if comment.is_empty() { "" } else { "\n" };
        format!("{comment}{gap}{document}")
    }
}

/// A value in a file with settings, see the [module](crate::settings#what-can-be-a-setting)
pub trait Setting: Sized {
    /// `None` after a mistake that the reader knows
    #[doc(hidden)]
    fn read(item: &Item, reader: &mut Reader<'_>) -> Option<Self>;

    #[doc(hidden)]
    fn write(&self) -> Item;

    /// Changes what is in the file already
    #[doc(hidden)]
    fn update(&self, item: &mut Item, writer: &mut Writer) {
        if !writer.is_save {
            return;
        }
        let new = self.write();
        let old = Self::read(item, &mut Reader::new("", ""));
        // The owner may write the same in another way, such as 1_000
        if old.is_some_and(|old| old.write().to_string() == new.to_string()) {
            return;
        }
        writer.has_changed = true;
        replace(item, new);
    }
}

fn parse<S: Settings>(reader: &mut Reader<'_>) -> Result<(S, DocumentMut)> {
    let document = Document::parse(reader.text).map_err(|error| {
        let start = error.span().map_or(0, |span| span.start);
        format!("{}: {}", reader.line(start), error.message())
    })?;
    let settings = S::read(document.as_item(), reader);
    settings
        .filter(|_| reader.mistakes.is_empty())
        .map(|settings| (settings, document.into_mut()))
        .ok_or_else(|| reader.mistakes.join("\n"))
}

/// Reads the settings of a file and collects every mistake in it
#[doc(hidden)]
pub struct Reader<'a> {
    file: &'a str,
    text: &'a str,
    path: Vec<String>,
    mistakes: Vec<String>,
    warnings: Vec<String>,
}

impl<'a> Reader<'a> {
    const fn new(file: &'a str, text: &'a str) -> Self {
        Self {
            file,
            text,
            path: Vec::new(),
            mistakes: Vec::new(),
            warnings: Vec::new(),
        }
    }

    fn line(&self, position: usize) -> String {
        let before = self.text.as_bytes().iter().take(position);
        let line = before.filter(|byte| **byte == b'\n').count() + 1;
        format!("{}, line {line}", self.file)
    }

    /// Adds a mistake, with what the setting has to be instead
    pub fn mistake<T>(&mut self, item: &Item, expected: &str) -> Option<T> {
        let line = self.line(item.span().map_or(0, |span| span.start));
        let path = self.path.join(".");
        let mistake = format!("{line}: {path} has to be {expected}");
        self.mistakes.push(mistake);
        None
    }

    pub fn table<'i>(&mut self, item: &'i Item, keys: &[&str]) -> Option<&'i dyn TableLike> {
        let Some(table) = item.as_table_like() else {
            return self.mistake(item, "a table");
        };
        for (key, _) in table.iter().filter(|(key, _)| !keys.contains(key)) {
            let position = table.get_key_value(key).and_then(|(key, _)| key.span());
            let line = self.line(position.map_or(0, |span| span.start));
            let path = self.path.iter().map(String::as_str).chain([key]);
            let path = path.collect::<Vec<_>>().join(".");
            self.warnings
                .push(format!("{line}: there is no setting {path}"));
        }
        Some(table)
    }

    pub fn field<T: Setting>(&mut self, table: &dyn TableLike, key: &str, default: T) -> Option<T> {
        let Some(item) = table.get(key) else {
            return Some(default);
        };
        self.path.push(key.into());
        let value = T::read(item, self);
        self.path.pop();
        value
    }
}

/// Writes settings into a file and leaves the rest of it alone
#[doc(hidden)]
pub struct Writer {
    /// Otherwise it only adds what is missing
    is_save: bool,
    has_changed: bool,
}

impl Writer {
    const fn new(is_save: bool) -> Self {
        Self {
            is_save,
            has_changed: false,
        }
    }

    pub fn field(&mut self, table: &mut Item, key: &str, text: &str, value: &impl Setting) {
        // `Item::get_mut` would add an empty one
        let old = table
            .as_table_like_mut()
            .and_then(|table| table.get_mut(key));
        if let Some(item) = old {
            value.update(item, self);
            return;
        }
        self.has_changed = true;
        let new = value.write();
        if let Some(table) = table.as_inline_table_mut() {
            if let Ok(new) = new.into_value() {
                table.insert(key, new);
            }
            return;
        }
        let Some(table) = table.as_table_mut() else {
            return;
        };
        let comment = comment(text);
        let is_first = table.is_empty();
        table.insert(key, new);
        match table.get_mut(key) {
            Some(Item::Table(table)) => table.decor_mut().set_prefix(format!("\n{comment}")),
            Some(Item::ArrayOfTables(tables)) => {
                if let Some(first) = tables.get_mut(0) {
                    first.decor_mut().set_prefix(format!("\n{comment}"));
                }
            }
            _ => {
                if let Some(mut key) = table.key_mut(key) {
                    let has_gap = !is_first && !comment.is_empty();
                    let gap = if has_gap { "\n" } else { "" };
                    key.leaf_decor_mut().set_prefix(format!("{gap}{comment}"));
                }
            }
        }
    }
}

/// Keeps the comments around the old value.
fn replace(item: &mut Item, mut new: Item) {
    match (&*item, &mut new) {
        (Item::Value(old), Item::Value(new)) => *new.decor_mut() = old.decor().clone(),
        (Item::ArrayOfTables(old), Item::ArrayOfTables(new)) => {
            if let (Some(old), Some(new)) = (old.get(0), new.get_mut(0)) {
                *new.decor_mut() = old.decor().clone();
            }
        }
        _ => {}
    }
    *item = new;
}

/// The lines of a doc comment as those of a TOML file.
fn comment(text: &str) -> String {
    let lines = text.lines().map(|line| format!("#{line}\n"));
    lines.collect()
}

impl Setting for bool {
    fn read(item: &Item, reader: &mut Reader<'_>) -> Option<Self> {
        let value = item.as_bool();
        value.or_else(|| reader.mistake(item, "true or false"))
    }

    fn write(&self) -> Item {
        value(*self)
    }
}

impl Setting for String {
    fn read(item: &Item, reader: &mut Reader<'_>) -> Option<Self> {
        let text = item.as_str().map(Into::into);
        text.or_else(|| reader.mistake(item, "a text in quotes"))
    }

    fn write(&self) -> Item {
        value(self)
    }
}

macro_rules! whole_numbers {
    ($($type:ty)*) => {
        $(
            impl Setting for $type {
                fn read(item: &Item, reader: &mut Reader<'_>) -> Option<Self> {
                    let number = item.as_integer();
                    number.and_then(|number| number.try_into().ok()).or_else(|| {
                        // TOML has no larger numbers
                        let max = i64::try_from(Self::MAX).unwrap_or(i64::MAX);
                        let range = format!("a whole number from {} to {max}", Self::MIN);
                        reader.mistake(item, &range)
                    })
                }

                fn write(&self) -> Item {
                    value(i64::try_from(*self).unwrap_or(i64::MAX))
                }
            }
        )*
    };
}

whole_numbers!(i8 i16 i32 i64 u8 u16 u32 u64 usize);

impl Setting for f64 {
    fn read(item: &Item, reader: &mut Reader<'_>) -> Option<Self> {
        let whole = item.as_integer().map(|number| number as Self);
        let number = item.as_float().or(whole);
        number.or_else(|| reader.mistake(item, "a number"))
    }

    fn write(&self) -> Item {
        value(*self)
    }
}

impl Setting for f32 {
    fn read(item: &Item, reader: &mut Reader<'_>) -> Option<Self> {
        f64::read(item, reader).map(|number| number as Self)
    }

    fn write(&self) -> Item {
        // 0.1 and not the 0.10000000149011612 that it is
        value(
            self.to_string()
                .parse()
                .unwrap_or_else(|_| Into::<f64>::into(*self)),
        )
    }
}

impl<T: Setting> Setting for Vec<T> {
    fn read(item: &Item, reader: &mut Reader<'_>) -> Option<Self> {
        let items: Vec<_> = match (item.as_array_of_tables(), item.as_array()) {
            (Some(tables), _) => tables.iter().cloned().map(Item::Table).collect(),
            (_, Some(values)) => values.iter().cloned().map(Item::Value).collect(),
            _ => return reader.mistake(item, "a list in [ ]"),
        };
        // All of them, because each can have a mistake
        let items: Vec<_> = items.iter().map(|item| T::read(item, reader)).collect();
        items.into_iter().collect()
    }

    fn write(&self) -> Item {
        let mut tables = ArrayOfTables::new();
        let mut values = Array::new();
        for item in self.iter().map(T::write) {
            match item.into_table() {
                Ok(mut table) => {
                    if !tables.is_empty() {
                        // The comments of the first one are enough
                        for (mut key, _) in table.iter_mut() {
                            key.leaf_decor_mut().clear();
                        }
                    }
                    tables.push(table);
                }
                Err(item) => {
                    if let Ok(item) = item.into_value() {
                        values.push(item);
                    }
                }
            }
        }
        if tables.is_empty() {
            value(values)
        } else {
            Item::ArrayOfTables(tables)
        }
    }
}

impl<T: Setting> Setting for BTreeMap<String, T> {
    fn read(item: &Item, reader: &mut Reader<'_>) -> Option<Self> {
        let Some(table) = item.as_table_like() else {
            return reader.mistake(item, "a table");
        };
        let mut settings = Self::new();
        let mut has_mistake = false;
        for (key, item) in table.iter() {
            reader.path.push(key.into());
            match T::read(item, reader) {
                Some(value) => _ = settings.insert(key.into(), value),
                None => has_mistake = true,
            }
            reader.path.pop();
        }
        (!has_mistake).then_some(settings)
    }

    fn write(&self) -> Item {
        new_table(|table, writer| self.update(table, writer))
    }

    fn update(&self, item: &mut Item, writer: &mut Writer) {
        if writer.is_save
            && let Some(table) = item.as_table_like_mut()
        {
            let mut gone: Vec<_> = table.iter().map(|(key, _)| key.to_owned()).collect();
            gone.retain(|key| !self.contains_key(key));
            for key in gone {
                table.remove(&key);
                writer.has_changed = true;
            }
        }
        for (key, value) in self {
            writer.field(item, key, "", value);
        }
    }
}

#[doc(hidden)]
pub fn new_table(fill: impl FnOnce(&mut Item, &mut Writer)) -> Item {
    let mut table = Item::Table(Table::new());
    fill(&mut table, &mut Writer::new(true));
    table
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::{DocumentMut, Reader, Setting, Writer};
    use crate::{Result, Settings};

    /// Everything about the shop
    ///
    /// Restart the server after a change
    #[derive(Settings)]
    #[settings(file = "shop.toml")]
    struct Shop {
        /// How many coins a new player gets
        #[default(100)]
        start_coins: u32,
        #[default("<gold>Shop")]
        title: String,
        /// The worlds with a shop
        #[default(["world", "world_nether"])]
        worlds: Vec<String>,
        r#type: Mode,
        /// What things cost
        prices: Prices,
        #[default([Reward { item: "stick".into(), count: 2 }, Reward::default()])]
        rewards: Vec<Reward>,
        limits: BTreeMap<String, u8>,
    }

    #[derive(Settings)]
    struct Prices {
        /// In coins
        #[default(12.5)]
        sword: f64,
        /// Per block
        #[default(0.1)]
        dirt: f32,
    }

    #[derive(Settings)]
    struct Reward {
        /// Without the `minecraft:`
        #[default("dirt")]
        item: String,
        #[default(1)]
        count: u8,
    }

    #[derive(Default, Settings)]
    enum Mode {
        #[default]
        Easy,
        VeryHard,
    }

    const NEW: &str = r#"# Everything about the shop
#
# Restart the server after a change

# How many coins a new player gets
start_coins = 100
title = "<gold>Shop"

# The worlds with a shop
worlds = ["world", "world_nether"]
type = "easy"

# What things cost
[prices]
# In coins
sword = 12.5

# Per block
dirt = 0.1

[[rewards]]
# Without the `minecraft:`
item = "stick"
count = 2

[[rewards]]
item = "dirt"
count = 1

[limits]
"#;

    fn parse(text: &str) -> Result<(Shop, DocumentMut)> {
        super::parse(&mut Reader::new("shop.toml", text))
    }

    fn update(settings: &Shop, mut document: DocumentMut, is_save: bool) -> (bool, String) {
        let mut writer = Writer::new(is_save);
        settings.update(document.as_item_mut(), &mut writer);
        (writer.has_changed, document.to_string())
    }

    #[test]
    fn a_new_file_has_the_defaults_and_comments() -> Result<()> {
        assert_eq!(Shop::default().new_file(), NEW);
        let (shop, document) = parse(NEW)?;
        assert_eq!(update(&shop, document, true), (false, NEW.to_owned()));
        Ok(())
    }

    #[test]
    fn an_update_adds_settings_and_keeps_the_rest() -> Result<()> {
        let text = "# My server\ntitle   = 'Mine' # nice\nworlds = []\nold = 1\n\n\
            [prices] # expensive\nsword = 1_000\n\n[limits]\ndirt = 3\n";
        let (mut shop, document) = parse(text)?;
        assert_eq!((shop.title.as_str(), shop.prices.sword), ("Mine", 1000.0));
        let (has_changed, text) = update(&shop, document, false);
        assert!(has_changed);
        let expected = r#"# My server
title   = 'Mine' # nice
worlds = []
old = 1

# How many coins a new player gets
start_coins = 100
type = "easy"

[prices] # expensive
sword = 1_000

# Per block
dirt = 0.1

[limits]
dirt = 3

[[rewards]]
# Without the `minecraft:`
item = "stick"
count = 2

[[rewards]]
item = "dirt"
count = 1
"#;
        assert_eq!(text, expected);

        // The plugin changes something itself
        shop.title = "New".into();
        shop.r#type = Mode::VeryHard;
        shop.limits = BTreeMap::from([("stone".into(), 5)]);
        let (_, document) = parse(&text)?;
        let expected = expected
            .replace("'Mine'", "\"New\"")
            .replace("easy", "very_hard")
            .replace("dirt = 3", "stone = 5");
        assert_eq!(update(&shop, document, true), (true, expected));
        Ok(())
    }

    #[test]
    fn mistakes_come_with_their_line() {
        let text = "start_coins = -1\ntitle = 5\nworlds = [\n  'a',\n  2,\n]\ntype = 'hard'\n\
            prices = { sword = 'x' }\nlimits = { dirt = 256 }\nrewards = 1\n";
        let expected =
            "shop.toml, line 1: start_coins has to be a whole number from 0 to 4294967295
shop.toml, line 2: title has to be a text in quotes
shop.toml, line 5: worlds has to be a text in quotes
shop.toml, line 7: type has to be \"easy\" or \"very_hard\"
shop.toml, line 8: prices.sword has to be a number
shop.toml, line 10: rewards has to be a list in [ ]
shop.toml, line 9: limits.dirt has to be a whole number from 0 to 255";
        assert_eq!(parse(text).err().as_deref(), Some(expected));
        let broken = parse("title = 'a'\n[prices\n").err();
        assert!(broken.is_some_and(|error| error.starts_with("shop.toml, line 2: ")));
    }
}
