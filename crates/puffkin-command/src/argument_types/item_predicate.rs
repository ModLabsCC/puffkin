use puffkin_data::data_component::DataComponent;
use puffkin_data::data_component_impl::DataComponentImpl;
use puffkin_data::data_component_impl::item_predicate::{
    is_partial_type, matches_count, matches_partial,
};
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::loaded_tags;
use puffkin_data::tag::{RegistryKey, get_tag_ids};
use puffkin_data::translation;
use puffkin_nbt::tag::NbtTag;
use puffkin_protocol::java::client::play::SuggestionProviders;
use puffkin_util::identifier::Identifier;
use puffkin_util::text::TextComponent;

use crate::argument_types::FromStringReader;
use crate::argument_types::argument_type::{ArgumentType, JavaClientArgumentType};
use crate::argument_types::item::{
    ERROR_MALFORMED_COMPONENT, ERROR_UNKNOWN_COMPONENT, component_names, item_names,
    parse_custom_data, read_component_value,
};
use crate::context::command_context::CommandContext;
use crate::errors::command_syntax_error::CommandSyntaxError;
use crate::errors::error_types::CommandErrorType;
use crate::snbt::SnbtParser;
use crate::string_reader::StringReader;
use crate::suggestion::suggestions::{Suggestions, SuggestionsBuilder};

pub const ERROR_UNKNOWN_ITEM: CommandErrorType<1> = CommandErrorType::new(
    translation::java::ARGUMENT_ITEM_ID_INVALID,
    translation::java::ARGUMENT_ITEM_ID_INVALID,
);

pub const ERROR_UNKNOWN_TAG: CommandErrorType<1> = CommandErrorType::new(
    translation::java::ARGUMENTS_ITEM_TAG_UNKNOWN,
    translation::java::ARGUMENTS_ITEM_TAG_UNKNOWN,
);

/// The pseudo component that tests the size of the stack.
const COUNT_ID: &str = "minecraft:count";

#[derive(Clone)]
pub struct ItemPredicate {
    items: ItemMatcher,
    /// Each entry lists alternatives, of which one has to hold.
    conditions: Vec<Vec<ItemTest>>,
}

#[derive(Clone)]
enum ItemMatcher {
    Item(&'static Item),
    Tag(Vec<u16>),
    Any,
}

#[derive(Clone)]
struct ItemTest {
    negated: bool,
    check: ItemCheck,
}

#[derive(Clone)]
enum ItemCheck {
    /// `count` without bounds.
    Always,
    Count(NbtTag),
    Has(DataComponent),
    Equals(DataComponent, Box<dyn DataComponentImpl>),
    Partial(String, NbtTag),
}

impl ItemPredicate {
    pub const ANY: Self = Self {
        items: ItemMatcher::Any,
        conditions: Vec::new(),
    };

    #[must_use]
    pub fn test(&self, stack: &ItemStack) -> bool {
        let item_matches = match &self.items {
            ItemMatcher::Any => true,
            ItemMatcher::Item(item) => stack.get_item().id == item.id,
            ItemMatcher::Tag(tag) => tag.contains(&stack.get_item().id),
        };
        item_matches
            && self
                .conditions
                .iter()
                .all(|alternatives| alternatives.iter().any(|test| test.matches(stack)))
    }
}

impl ItemTest {
    fn matches(&self, stack: &ItemStack) -> bool {
        let matches = match &self.check {
            ItemCheck::Always => true,
            ItemCheck::Count(bounds) => matches_count(bounds, stack),
            ItemCheck::Has(component) => stack.get_data_component_by_id(*component).is_some(),
            ItemCheck::Equals(component, expected) => stack
                .get_data_component_by_id(*component)
                .is_some_and(|actual| actual.equal(expected.as_ref())),
            ItemCheck::Partial(id, test) => matches_partial(id, test, stack),
        };
        matches != self.negated
    }
}

/// What would have been right at the furthest place reading got to (`ErrorCollector.LongestOnly`).
#[derive(Default)]
struct Expected {
    cursor: usize,
    options: Vec<Expectation>,
}

enum Expectation {
    Item,
    Tag,
    /// A component or `count`. The ids of partial tests are all components too.
    Condition,
    Symbol(char),
}

impl Expected {
    /// Forgets what was expected before `cursor`.
    fn move_to(&mut self, cursor: usize) {
        if cursor > self.cursor {
            self.cursor = cursor;
            self.options.clear();
        }
    }

    fn add(&mut self, reader: &StringReader, option: Expectation) {
        self.move_to(reader.cursor());
        self.options.push(option);
    }

    /// Skips `c` and the whitespace in front of it, as `StringReaderTerms.character` does.
    fn skip_symbol(&mut self, reader: &mut StringReader, c: char) -> bool {
        reader.skip_whitespace();
        let found = reader.peek() == Some(c);
        if found {
            reader.skip();
            self.move_to(reader.cursor());
        } else {
            self.add(reader, Expectation::Symbol(c));
        }
        found
    }
}

impl Expectation {
    fn suggest(&self, builder: SuggestionsBuilder) -> SuggestionsBuilder {
        match self {
            Self::Item => builder.filter_and_suggest_resources("", item_names()),
            Self::Tag => {
                let loaded = loaded_tags::snapshot();
                let tags = loaded.all(RegistryKey::Item).into_iter();
                builder.filter_and_suggest_resources("", tags.map(|(tag, _)| tag))
            }
            Self::Condition => {
                let ids = component_names().chain([COUNT_ID]);
                builder.filter_and_suggest_resources("", ids)
            }
            Self::Symbol(symbol) => builder.filter_and_suggest_one(symbol.to_string()),
        }
    }
}

/// Reads the `conditions` of vanilla's `ComponentPredicateParser`, brackets included.
fn read_conditions(
    reader: &mut StringReader,
    expected: &mut Expected,
) -> Result<Vec<Vec<ItemTest>>, CommandSyntaxError> {
    let mut conditions = Vec::new();
    reader.expect('[')?;
    if expected.skip_symbol(reader, ']') {
        return Ok(conditions);
    }
    loop {
        let mut alternatives = vec![read_test(reader, expected)?];
        while expected.skip_symbol(reader, '|') {
            alternatives.push(read_test(reader, expected)?);
        }
        conditions.push(alternatives);
        if !expected.skip_symbol(reader, ',') {
            break;
        }
    }
    expected.add(reader, Expectation::Symbol(']'));
    reader.expect(']')?;
    expected.move_to(reader.cursor());
    Ok(conditions)
}

fn read_test(
    reader: &mut StringReader,
    expected: &mut Expected,
) -> Result<ItemTest, CommandSyntaxError> {
    let negated = expected.skip_symbol(reader, '!');
    reader.skip_whitespace();
    let start = reader.cursor();
    expected.add(reader, Expectation::Condition);
    let id = Identifier::from_reader(reader)?.to_string();
    let component = DataComponent::try_from_name(&id).filter(|component| !component.is_transient());

    let check = if let Some(component) = component {
        if expected.skip_symbol(reader, '~') {
            reader.skip_whitespace();
            let mut test = SnbtParser::parse_for_commands(reader)?;
            if component == DataComponent::CustomData {
                test = parse_custom_data(test);
            }
            if is_partial_type(&id) {
                ItemCheck::Partial(id, test)
            } else {
                // Every other component has a predicate without fields, which tests its presence.
                ItemCheck::Has(component)
            }
        } else if expected.skip_symbol(reader, '=') {
            ItemCheck::Equals(component, read_component_value(reader, component)?)
        } else {
            ItemCheck::Has(component)
        }
    } else if id == COUNT_ID {
        if expected.skip_symbol(reader, '=') || expected.skip_symbol(reader, '~') {
            ItemCheck::Count(read_count_bounds(reader)?)
        } else {
            ItemCheck::Always
        }
    } else {
        reader.set_cursor(start);
        return Err(ERROR_UNKNOWN_COMPONENT.create(reader, TextComponent::text(id)));
    };
    Ok(ItemTest { negated, check })
}

fn read_count_bounds(reader: &mut StringReader) -> Result<NbtTag, CommandSyntaxError> {
    reader.skip_whitespace();
    let start = reader.cursor();
    let bounds = SnbtParser::parse_for_commands(reader)?;
    if bounds.as_numeric_int().is_some() || bounds.extract_compound().is_some() {
        return Ok(bounds);
    }
    let value = reader.string()[start..reader.cursor()].to_string();
    reader.set_cursor(start);
    Err(ERROR_MALFORMED_COMPONENT.create(
        reader,
        TextComponent::text(COUNT_ID),
        TextComponent::text(value),
    ))
}

fn read_predicate(
    reader: &mut StringReader,
    expected: &mut Expected,
) -> Result<ItemPredicate, CommandSyntaxError> {
    expected.add(reader, Expectation::Item);
    let items = if expected.skip_symbol(reader, '#') {
        expected.add(reader, Expectation::Tag);
        let start = reader.cursor();
        while let Some(c) = reader.peek() {
            if c.is_alphanumeric() || c == '_' || c == ':' || c == '/' || c == '.' || c == '-' {
                reader.skip();
            } else {
                break;
            }
        }
        let tag_str = &reader.string()[start..reader.cursor()];
        let normalized = if tag_str.contains(':') {
            tag_str.to_string()
        } else {
            format!("minecraft:{tag_str}")
        };
        let stripped = normalized.strip_prefix("minecraft:").unwrap_or(&normalized);

        let tag_ids = get_tag_ids(RegistryKey::Item, &normalized)
            .or_else(|| get_tag_ids(RegistryKey::Item, stripped));

        let items = match tag_ids {
            Some(ids) => ids.to_vec(),
            None => {
                return Err(ERROR_UNKNOWN_TAG.create(reader, TextComponent::text(normalized)));
            }
        };

        ItemMatcher::Tag(items)
    } else {
        expected.add(reader, Expectation::Symbol('*'));
        let start = reader.cursor();
        while let Some(c) = reader.peek() {
            if c.is_alphanumeric()
                || c == '_'
                || c == ':'
                || c == '/'
                || c == '.'
                || c == '-'
                || c == '*'
            {
                reader.skip();
            } else {
                break;
            }
        }
        let item_str = &reader.string()[start..reader.cursor()];
        if item_str == "*" {
            ItemMatcher::Any
        } else {
            let normalized = if item_str.contains(':') {
                item_str.to_string()
            } else {
                format!("minecraft:{item_str}")
            };
            let stripped = normalized.strip_prefix("minecraft:").unwrap_or(&normalized);

            let item = Item::from_registry_key(&normalized)
                .or_else(|| Item::from_registry_key(stripped))
                .ok_or_else(|| {
                    ERROR_UNKNOWN_ITEM.create(reader, TextComponent::text(normalized))
                })?;

            ItemMatcher::Item(item)
        }
    };

    let conditions = if reader.peek() == Some('[') {
        read_conditions(reader, expected)?
    } else {
        expected.add(reader, Expectation::Symbol('['));
        Vec::new()
    };
    Ok(ItemPredicate { items, conditions })
}

/// `Grammar.parseForSuggestions`: whatever would have been right where reading ends.
fn suggest_predicate(builder: &SuggestionsBuilder) -> Suggestions {
    let mut reader = StringReader::new(builder.input.as_str());
    reader.set_cursor(builder.start);
    let mut expected = Expected::default();
    let _ = read_predicate(&mut reader, &mut expected);
    let builder = builder.create_offset(expected.cursor);
    let options = expected.options.iter();
    options
        .fold(builder, |builder, option| option.suggest(builder))
        .build()
}

pub struct ItemPredicateArgumentType;

impl<S: crate::source::CommandSource> ArgumentType<S> for ItemPredicateArgumentType {
    type Item = ItemPredicate;

    fn parse(&self, reader: &mut StringReader) -> Result<Self::Item, CommandSyntaxError> {
        read_predicate(reader, &mut Expected::default())
    }

    fn client_side_parser(&self) -> JavaClientArgumentType {
        JavaClientArgumentType::ItemPredicate
    }

    fn examples(&self) -> Vec<String> {
        examples!(
            "*",
            "stick",
            "minecraft:stick",
            "stick[custom_data={foo:bar}]",
            "stick[!custom_data]",
            "#stick",
            "#stick[custom_data~{foo:bar}]"
        )
    }

    fn list_suggestions(
        &self,
        _context: &CommandContext<S>,
        builder: SuggestionsBuilder,
    ) -> Suggestions {
        suggest_predicate(&builder)
    }

    /// Clients only know the items of the game.
    fn override_suggestion_providers(&self) -> Option<SuggestionProviders> {
        Some(SuggestionProviders::AskServer)
    }
}

impl ItemPredicateArgumentType {
    pub fn get<S: crate::source::CommandSource>(
        context: &CommandContext<S>,
        name: &str,
    ) -> Result<ItemPredicate, CommandSyntaxError> {
        Ok(context.get_argument::<ItemPredicate>(name)?.clone())
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::source::DummySource;
    use crate::suggestion::Suggestion;
    use puffkin_data::data_component_impl::CustomDataImpl;
    use puffkin_nbt::compound::NbtCompound;

    fn parse(input: &str) -> Result<ItemPredicate, CommandSyntaxError> {
        let mut reader = StringReader::new(input);
        let predicate = ArgumentType::<DummySource>::parse(&ItemPredicateArgumentType, &mut reader);
        assert!(predicate.is_err() || !reader.can_read_char(), "{input}");
        predicate
    }

    #[test]
    fn conditions_test_the_components_of_the_stack() {
        let mut data = NbtCompound::new();
        data.put_int("foo", 1);
        data.put_int("bar", 2);
        let mut stick = ItemStack::new(3, &Item::STICK);
        stick.set_data_component(CustomDataImpl::new(data));

        for (input, expected) in [
            ("*", true),
            ("stick[]", true),
            ("stone[custom_data]", false),
            ("*[custom_data~{foo:1}]", true),
            ("*[custom_data~{foo:2}]", false),
            ("stick[custom_data={foo:1}]", false),
            ("stick[ custom_data = '{foo:1,bar:2}' ]", true),
            ("stick[!custom_data]", false),
            ("stick[custom_data~{foo:2}|count=3]", true),
            ("stick[custom_data~{foo:1},count~{min:4}]", false),
            ("stick[max_stack_size=64,!damage]", true),
        ] {
            assert_eq!(parse(input).unwrap().test(&stick), expected, "{input}");
        }
    }

    #[test]
    fn malformed_conditions_are_rejected() {
        for input in [
            "stick[",
            "stick[custom_data",
            "stick[custom_data,]",
            "stick[custom_data=]",
            "stick[unknown]",
            "stick[unknown~{}]",
            "stick[count=many]",
        ] {
            assert!(parse(input).is_err(), "{input}");
        }
    }

    fn suggest(input: &str) -> (usize, String) {
        let suggestions = suggest_predicate(&SuggestionsBuilder::new(input, 0));
        let texts: Vec<String> = suggestions
            .suggestions
            .iter()
            .map(Suggestion::text_as_string)
            .collect();
        (suggestions.range.start, texts.join(" "))
    }

    /// The expected answers are those of vanilla's `ItemPredicateArgument`.
    #[test]
    fn suggests_items_and_conditions() {
        for (input, start, expected) in [
            (
                "stic",
                0,
                "minecraft:carrot_on_a_stick minecraft:debug_stick minecraft:stick \
                 minecraft:sticky_piston minecraft:warped_fungus_on_a_stick",
            ),
            ("stick", 5, "["),
            ("*", 1, "["),
            ("stick[]", 0, ""),
            (
                "stick[dam",
                6,
                "minecraft:damage minecraft:damage_resistant minecraft:damage_type \
                 minecraft:max_damage",
            ),
            ("stick[cou", 6, "minecraft:count"),
            ("stick[count", 11, ", = ] | ~"),
            ("stick[count=1", 13, ", ] |"),
            ("stick[custom_name", 17, ", = ] | ~"),
            ("stick[damage~", 0, ""),
            ("stick[damage=1", 14, ", ] |"),
            (
                "stick[damage=1|cust",
                15,
                "minecraft:custom_data minecraft:custom_model_data minecraft:custom_name",
            ),
            ("stick[ !damage = 1 , max_d", 21, "minecraft:max_damage"),
            ("stick[!!", 0, ""),
            ("stick[damage=1]", 0, ""),
            ("stick[unknown~", 0, ""),
            ("stick[creative_slot", 0, ""),
        ] {
            assert_eq!(suggest(input), (start, expected.to_owned()), "{input}");
        }
        for (input, start, symbols) in [
            ("", 0, "# * "),
            ("stick[", 6, "! ] "),
            ("stick[!", 7, ""),
            ("stick[damage=1,", 15, "! "),
        ] {
            let (at, all) = suggest(input);
            assert_eq!(at, start, "{input}");
            assert!(
                all.strip_prefix(symbols)
                    .is_some_and(|names| names.starts_with("minecraft:a")),
                "{input}: {all}"
            );
        }
    }

    #[test]
    fn suggests_tags_after_the_hash() {
        let (start, tags) = suggest("#log");
        assert_eq!(start, 1);
        assert!(tags.split(' ').any(|tag| tag == "minecraft:logs"), "{tags}");
        assert_eq!(suggest("#logs"), (5, "[".to_owned()));
    }
}
