//! Items that look different because of a resource pack.
//!
//! On Java the pack itself decides that. On Bedrock each look is an item of its own, and the item
//! mappings of Geyser, which `PackForge` writes with a pack, say when to show it.

use std::{
    collections::{HashMap, HashSet},
    io::{Cursor, Read},
    sync::{PoisonError, RwLock},
};

use puffkin_data::{
    data_component_impl::{CustomModelDataImpl, ItemModelImpl},
    item::Item,
    item_stack::ItemStack,
};
use serde::Deserialize;
use serde_json::Value;

use super::custom_items::is_built_into_the_client;
use crate::net::remote_packs::PackError;

/// Above the ids of custom items.
pub const FIRST_ID: i16 = 20_000;
/// Geyser's, for names without one.
const DEFAULT_NAMESPACE: &str = "geyser_custom";
const MAX_FILE_BYTES: u64 = 32 * 1024 * 1024;

/// A look of an item, as the mappings of a pack describe it.
#[derive(Debug, PartialEq)]
pub struct Look {
    pub base: &'static Item,
    /// What the client calls it, and the models in the pack too.
    pub name: String,
    /// The key of its picture in the pack.
    pub icon: String,
    pub is_handheld: bool,
    pub allows_off_hand: bool,
    /// The component `item_model` of the stacks that it is for, without `minecraft:`.
    model: String,
    priority: i32,
    needs_only_one: bool,
    conditions: Vec<Condition>,
}

#[derive(Debug, PartialEq)]
enum Condition {
    Text { index: usize, value: String },
    Flag { index: usize, expected: bool },
    IsDamaged(bool),
    IsBroken(bool),
    AtLeast { amount: Amount, threshold: f32 },
}

#[derive(Debug, PartialEq)]
enum Amount {
    Number { index: usize },
    Damage { is_share: bool },
    Count { is_share: bool },
}

/// A look with the id that clients know it by.
#[derive(Debug)]
pub struct MappedItem {
    pub id: i16,
    pub look: Look,
}

/// The looks that a client knows, best match first.
#[derive(Debug, Default)]
pub struct MappedItems {
    pub items: Vec<&'static MappedItem>,
    by_base: HashMap<u16, Vec<&'static MappedItem>>,
}

/// Clients that know the same looks get the same packets.
impl PartialEq for MappedItems {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl Eq for MappedItems {}

/// Every look that a client was told about. An id never gets another meaning, because clients only
/// learn them when they join.
static KNOWN: RwLock<Vec<&'static MappedItem>> = RwLock::new(Vec::new());

impl MappedItem {
    /// `None` if there are no ids left.
    fn register(look: Look) -> Option<&'static Self> {
        let mut known = KNOWN.write().unwrap_or_else(PoisonError::into_inner);
        if let Some(item) = known.iter().find(|item| item.look == look) {
            return Some(item);
        }
        let id = FIRST_ID.checked_add(i16::try_from(known.len()).ok()?)?;
        let item: &'static Self = Box::leak(Box::new(Self { id, look }));
        known.push(item);
        Some(item)
    }

    #[must_use]
    pub fn by_id(id: i16) -> Option<&'static Self> {
        let index = usize::try_from(id.checked_sub(FIRST_ID)?).ok()?;
        let known = KNOWN.read().unwrap_or_else(PoisonError::into_inner);
        known.get(index).copied()
    }
}

impl MappedItems {
    /// All looks in the mappings of some packs. The first pack goes on top.
    #[must_use]
    pub fn new<'a>(packs: impl IntoIterator<Item = &'a [&'static MappedItem]>) -> Self {
        let mut names = HashSet::new();
        let mut items = Self::default();
        for item in packs.into_iter().flatten().copied() {
            // Clients refuse two items with one name
            if names.insert(&*item.look.name) {
                items.items.push(item);
                items
                    .by_base
                    .entry(item.look.base.id)
                    .or_default()
                    .push(item);
            }
        }
        for items in items.by_base.values_mut() {
            items.sort_by(|a, b| a.look.compare(&b.look));
        }
        items
    }

    #[must_use]
    pub fn has_the_items_of(&self, other: &Self) -> bool {
        self.items
            .iter()
            .map(|item| item.id)
            .eq(other.items.iter().map(|item| item.id))
    }

    #[must_use]
    pub fn find(&self, stack: &ItemStack) -> Option<&'static MappedItem> {
        let items = self.by_base.get(&stack.item.base().id)?;
        let model = stack.get_data_component::<ItemModelImpl>();
        let model = model.map_or(stack.item.registry_key, |model| &model.id);
        let model = without_minecraft(model);
        items
            .iter()
            .find(|item| item.look.model == model && item.look.is_for(stack))
            .copied()
    }
}

/// Reads the zip file with mappings that `PackForge` makes. Looks that need something that Puffkin
/// does not know are left out, and their number is the second value.
pub fn read(data: &[u8]) -> Result<(Vec<&'static MappedItem>, usize), PackError> {
    #[derive(Deserialize)]
    struct MappingFile {
        /// Files for blocks have none.
        #[serde(default)]
        items: HashMap<String, Value>,
    }

    let mut archive = zip::ZipArchive::new(Cursor::new(data))?;
    let mut items = Vec::new();
    let mut left_out = 0;
    for index in 0..archive.len() {
        let file = archive.by_index(index)?;
        if !file.name()?.ends_with(".json") {
            continue;
        }
        let file = std::io::read_to_string(file.take(MAX_FILE_BYTES))?;
        let file: MappingFile = serde_json::from_str(file.trim_start_matches('\u{feff}'))?;
        for (base, entries) in file.items {
            let base = Item::from_registry_key(without_minecraft(&base));
            let mut add = |entry| {
                let item = base
                    .and_then(|base| Look::new(base, entry))
                    .and_then(MappedItem::register);
                left_out += usize::from(item.is_none());
                items.extend(item);
            };
            read_entries(entries, None, &mut add);
        }
    }
    Ok((items, left_out))
}

/// Hands on every single look, those in groups with the model of the group.
fn read_entries(entries: Value, model: Option<&str>, add: &mut impl FnMut(Option<Entry>)) {
    let Value::Array(entries) = entries else {
        return add(None);
    };
    for entry in entries {
        let Ok(mut entry) = serde_json::from_value::<Entry>(entry) else {
            add(None);
            continue;
        };
        if entry.model.is_none() {
            entry.model = model.map(ToOwned::to_owned);
        }
        if entry.kind == EntryKind::Group {
            read_entries(entry.definitions, entry.model.as_deref(), add);
        } else {
            add(Some(entry));
        }
    }
}

#[derive(Default, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum EntryKind {
    Group,
    #[default]
    Definition,
    /// Only a number, like in packs for versions before 1.21.4.
    Legacy,
}

#[derive(Deserialize)]
struct Entry {
    #[serde(default, rename = "type")]
    kind: EntryKind,
    model: Option<String>,
    #[serde(default)]
    definitions: Value,
    #[serde(default)]
    bedrock_identifier: String,
    custom_model_data: Option<f32>,
    #[serde(default)]
    priority: i32,
    #[serde(default)]
    predicate_strategy: Strategy,
    #[serde(default)]
    predicate: Predicates,
    #[serde(default)]
    bedrock_options: Options,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Strategy {
    #[default]
    And,
    Or,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Predicates {
    One(Predicate),
    Several(Vec<Predicate>),
}

impl Default for Predicates {
    fn default() -> Self {
        Self::Several(Vec::new())
    }
}

#[derive(Deserialize)]
struct Predicate {
    #[serde(rename = "type")]
    kind: String,
    property: String,
    #[serde(default)]
    index: usize,
    expected: Option<bool>,
    value: Option<String>,
    threshold: Option<f32>,
    scale: Option<f32>,
    #[serde(default)]
    normalize: bool,
}

#[derive(Default, Deserialize)]
struct Options {
    icon: Option<String>,
    #[serde(default)]
    icons: Icons,
    allow_offhand: Option<bool>,
    #[serde(default)]
    display_handheld: bool,
}

#[derive(Default, Deserialize)]
struct Icons {
    default: Option<String>,
}

impl Predicate {
    /// `None` if Puffkin does not know it.
    fn condition(self) -> Option<Condition> {
        let index = self.index;
        let expected = self.expected.unwrap_or(true);
        let is_share = self.normalize;
        let amount = match (&*self.kind, &*self.property) {
            ("match", "custom_model_data") => {
                let value = self.value?;
                return Some(Condition::Text { index, value });
            }
            ("condition", "custom_model_data") => return Some(Condition::Flag { index, expected }),
            ("condition", "damaged") => return Some(Condition::IsDamaged(expected)),
            ("condition", "broken") => return Some(Condition::IsBroken(expected)),
            ("range_dispatch", "custom_model_data") => Amount::Number { index },
            ("range_dispatch", "damage") => Amount::Damage { is_share },
            ("range_dispatch", "count") => Amount::Count { is_share },
            _ => return None,
        };
        let threshold = self.threshold? / self.scale.unwrap_or(1.0);
        Some(Condition::AtLeast { amount, threshold })
    }
}

impl Look {
    /// `None` if it is no look, or one that would not work.
    fn new(base: &'static Item, entry: Option<Entry>) -> Option<Self> {
        let entry = entry?;
        if entry.bedrock_identifier.is_empty() || is_built_into_the_client(base) {
            return None;
        }
        let predicates = match entry.predicate {
            Predicates::One(predicate) => vec![predicate],
            Predicates::Several(predicates) => predicates,
        };
        let mut conditions: Vec<_> = predicates
            .into_iter()
            .map(Predicate::condition)
            .collect::<Option<_>>()?;
        let model = if entry.kind == EntryKind::Legacy {
            conditions.push(Condition::AtLeast {
                amount: Amount::Number { index: 0 },
                threshold: entry.custom_model_data?,
            });
            base.registry_key.to_owned()
        } else {
            entry.model?
        };
        let name = if entry.bedrock_identifier.contains(':') {
            entry.bedrock_identifier
        } else {
            format!("{DEFAULT_NAMESPACE}:{}", entry.bedrock_identifier)
        };
        let options = entry.bedrock_options;
        Some(Self {
            base,
            icon: options
                .icon
                .or(options.icons.default)
                .unwrap_or_else(|| super::custom_items::icon(&name)),
            name,
            is_handheld: options.display_handheld,
            allows_off_hand: options.allow_offhand.unwrap_or(true),
            model: without_minecraft(&model).to_owned(),
            priority: entry.priority,
            needs_only_one: matches!(entry.predicate_strategy, Strategy::Or),
            conditions,
        })
    }

    fn is_for(&self, stack: &ItemStack) -> bool {
        let mut conditions = self.conditions.iter();
        if self.needs_only_one && !self.conditions.is_empty() {
            conditions.any(|condition| condition.holds(stack))
        } else {
            conditions.all(|condition| condition.holds(stack))
        }
    }

    /// In the order that Geyser tries them, which puts the narrower one first.
    fn compare(&self, other: &Self) -> std::cmp::Ordering {
        let threshold = |look: &Self| {
            let thresholds = look
                .conditions
                .iter()
                .filter_map(|condition| match condition {
                    Condition::AtLeast { threshold, .. } => Some(*threshold),
                    _ => None,
                });
            thresholds.fold(f32::MIN, f32::max)
        };
        (other.priority.cmp(&self.priority))
            .then(other.conditions.len().cmp(&self.conditions.len()))
            .then(threshold(other).total_cmp(&threshold(self)))
    }
}

impl Condition {
    fn holds(&self, stack: &ItemStack) -> bool {
        let data = stack.get_data_component::<CustomModelDataImpl>();
        match self {
            Self::Text { index, value } => {
                data.and_then(|data| data.strings.get(*index)) == Some(value)
            }
            Self::Flag { index, expected } => {
                let flag = data.and_then(|data| data.flags.get(*index).copied());
                flag.unwrap_or_default() == *expected
            }
            Self::IsDamaged(expected) => (stack.get_damage() > 0) == *expected,
            Self::IsBroken(expected) => {
                let max = stack.get_max_damage();
                max.is_some_and(|max| stack.get_damage() >= max - 1) == *expected
            }
            Self::AtLeast { amount, threshold } => {
                let share = |amount: f32, max: f32, is_share| {
                    if is_share {
                        (amount / max.max(1.0)).clamp(0.0, 1.0)
                    } else {
                        amount
                    }
                };
                let amount = match amount {
                    Amount::Number { index } => {
                        let number = data.and_then(|data| data.floats.get(*index).copied());
                        number.unwrap_or_default()
                    }
                    Amount::Damage { is_share } => {
                        let max = stack.get_max_damage().unwrap_or_default();
                        share(stack.get_damage() as f32, max as f32, *is_share)
                    }
                    Amount::Count { is_share } => share(
                        stack.item_count.into(),
                        stack.get_max_stack_size().into(),
                        *is_share,
                    ),
                };
                amount >= *threshold
            }
        }
    }
}

fn without_minecraft(name: &str) -> &str {
    name.strip_prefix("minecraft:").unwrap_or(name)
}

#[cfg(test)]
pub(crate) mod tests {
    use std::io::Write;

    use puffkin_data::data_component_impl::DamageImpl;
    use serde_json::json;
    use zip::{ZipWriter, write::SimpleFileOptions};

    use super::*;

    /// A file like those of `PackForge`.
    pub fn zipped(items: &Value) -> Vec<u8> {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, content) in [
            (
                "geyser_item_mappings.json",
                json!({ "format_version": 2, "items": items }),
            ),
            (
                "geyser_block_mappings.json",
                json!({ "format_version": 1, "blocks": {} }),
            ),
        ] {
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            zip.write_all(content.to_string().as_bytes()).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    fn text(value: &str) -> Value {
        json!({ "type": "match", "property": "custom_model_data", "value": value })
    }

    fn at_least(property: &str, threshold: f32) -> Value {
        json!({ "type": "range_dispatch", "property": property, "threshold": threshold })
    }

    fn with_data(base: &'static Item, strings: &[&str], floats: &[f32]) -> ItemStack {
        let mut stack = ItemStack::new(1, base);
        stack.set_data_component(CustomModelDataImpl {
            strings: strings.iter().map(|&text| text.to_owned()).collect(),
            floats: floats.to_vec(),
            flags: Vec::new(),
            colors: Vec::new(),
        });
        stack
    }

    #[test]
    fn a_stack_gets_the_look_that_its_components_ask_for() {
        let look = |name: &str, predicate: Value| json!({ "type": "definition", "bedrock_identifier": name, "predicate": predicate });
        let file = zipped(&json!({
            "minecraft:paper": [{
                "type": "group",
                "model": "minecraft:paper",
                "definitions": [
                    look("test:hat", text("hat")),
                    look("test:gold_hat", json!([text("hat"), {
                        "type": "range_dispatch", "property": "custom_model_data",
                        "index": 1, "threshold": 8, "scale": 2,
                    }])),
                    look("test:trimmed", json!({
                        "type": "match", "property": "trim_material", "value": "minecraft:gold",
                    })),
                ],
            }, {
                "bedrock_identifier": "ticket", "model": "test:ticket",
            }],
            "minecraft:stick": [
                { "type": "legacy", "bedrock_identifier": "test:one", "custom_model_data": 1 },
                { "type": "legacy", "bedrock_identifier": "test:five", "custom_model_data": 5 },
            ],
            "minecraft:iron_sword": [{
                "bedrock_identifier": "test:worn", "model": "iron_sword",
                "predicate_strategy": "or",
                "predicate": [at_least("damage", 100.0), text("worn")],
            }],
            "minecraft:bow": [{ "bedrock_identifier": "test:bow", "model": "minecraft:bow" }],
        }));
        let (items, left_out) = read(&file).unwrap();
        assert_eq!(left_out, 2, "the trim and the bow");
        let items = MappedItems::new([&*items]);
        let find = |stack: &ItemStack| items.find(stack).map(|item| &*item.look.name);

        assert_eq!(find(&ItemStack::new(1, &Item::PAPER)), None);
        assert_eq!(find(&with_data(&Item::PAPER, &["cap"], &[])), None);
        assert_eq!(
            find(&with_data(&Item::PAPER, &["hat"], &[])),
            Some("test:hat")
        );
        assert_eq!(
            find(&with_data(&Item::PAPER, &["hat"], &[0.0, 4.0])),
            Some("test:gold_hat")
        );
        assert_eq!(find(&with_data(&Item::MAP, &["hat"], &[])), None);
        let mut ticket = with_data(&Item::PAPER, &["hat"], &[]);
        ticket.set_data_component(ItemModelImpl {
            id: "test:ticket".into(),
        });
        assert_eq!(find(&ticket), Some("geyser_custom:ticket"));

        assert_eq!(
            find(&with_data(&Item::STICK, &[], &[4.0])),
            Some("test:one")
        );
        assert_eq!(
            find(&with_data(&Item::STICK, &[], &[6.0])),
            Some("test:five")
        );

        assert_eq!(find(&ItemStack::new(1, &Item::IRON_SWORD)), None);
        assert_eq!(
            find(&with_data(&Item::IRON_SWORD, &["worn"], &[])),
            Some("test:worn")
        );
        let mut sword = ItemStack::new(1, &Item::IRON_SWORD);
        sword.set_data_component(DamageImpl { damage: 100 });
        assert_eq!(find(&sword), Some("test:worn"));
    }

    #[test]
    fn a_look_keeps_its_id_as_long_as_it_stays_the_same() {
        let pack = |value: &str| {
            let file = zipped(&json!({ "minecraft:paper": [{
                "bedrock_identifier": "test:badge", "model": "paper", "predicate": text(value),
            }]}));
            read(&file).unwrap().0
        };
        let first = pack("badge");
        assert_eq!(pack("badge")[0].id, first[0].id);
        let other = pack("sign");
        assert_ne!(other[0].id, first[0].id);
        assert_eq!(
            MappedItem::by_id(first[0].id).unwrap().look.base,
            &Item::PAPER
        );
        assert!(MappedItem::by_id(FIRST_ID - 1).is_none());

        // A client cannot tell two items with one name apart, so the upper pack wins
        let both = MappedItems::new([&*other, &*first]);
        assert_eq!(both.items.len(), 1);
        assert!(
            both.find(&with_data(&Item::PAPER, &["sign"], &[]))
                .is_some()
        );
        assert!(
            both.find(&with_data(&Item::PAPER, &["badge"], &[]))
                .is_none()
        );
    }
}
