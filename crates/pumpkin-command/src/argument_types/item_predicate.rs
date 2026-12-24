use pumpkin_data::data_component::DataComponent;
use pumpkin_data::data_component_impl::DataComponentImpl;
use pumpkin_data::data_component_impl::item_predicate::{
    is_partial_type, matches_count, matches_partial,
};
use pumpkin_data::item::Item;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::tag::{RegistryKey, get_tag_ids};
use pumpkin_data::translation;
use pumpkin_nbt::tag::NbtTag;
use pumpkin_util::identifier::Identifier;
use pumpkin_util::text::TextComponent;

use crate::argument_types::FromStringReader;
use crate::argument_types::argument_type::{ArgumentType, JavaClientArgumentType};
use crate::argument_types::item::{
    ERROR_MALFORMED_COMPONENT, ERROR_UNKNOWN_COMPONENT, parse_custom_data, read_component_value,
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

pub const ERROR_UNKNOWN_PREDICATE: CommandErrorType<1> = CommandErrorType::new(
    translation::java::ARGUMENTS_ITEM_PREDICATE_UNKNOWN,
    translation::java::ARGUMENTS_ITEM_PREDICATE_UNKNOWN,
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

/// Skips `c` and the whitespace in front of it, as `StringReaderTerms.character` does.
fn skip_symbol(reader: &mut StringReader, c: char) -> bool {
    reader.skip_whitespace();
    let found = reader.peek() == Some(c);
    if found {
        reader.skip();
    }
    found
}

/// Reads the `conditions` of vanilla's `ComponentPredicateParser`, brackets included.
fn read_conditions(reader: &mut StringReader) -> Result<Vec<Vec<ItemTest>>, CommandSyntaxError> {
    let mut conditions = Vec::new();
    reader.expect('[')?;
    if skip_symbol(reader, ']') {
        return Ok(conditions);
    }
    loop {
        let mut alternatives = vec![read_test(reader)?];
        while skip_symbol(reader, '|') {
            alternatives.push(read_test(reader)?);
        }
        conditions.push(alternatives);
        if !skip_symbol(reader, ',') {
            break;
        }
    }
    reader.expect(']')?;
    Ok(conditions)
}

fn read_test(reader: &mut StringReader) -> Result<ItemTest, CommandSyntaxError> {
    let negated = skip_symbol(reader, '!');
    reader.skip_whitespace();
    let start = reader.cursor();
    let id = Identifier::from_reader(reader)?.to_string();
    let component = DataComponent::try_from_name(&id).filter(|component| !component.is_transient());

    let check = if id == COUNT_ID {
        if skip_symbol(reader, '=') || skip_symbol(reader, '~') {
            ItemCheck::Count(read_count_bounds(reader)?)
        } else {
            ItemCheck::Always
        }
    } else if skip_symbol(reader, '~') {
        if is_partial_type(&id) {
            reader.skip_whitespace();
            let mut test = SnbtParser::parse_for_commands(reader)?;
            if component == Some(DataComponent::CustomData) {
                test = parse_custom_data(test);
            }
            ItemCheck::Partial(id, test)
        } else if let Some(component) = component {
            // Every other component has a predicate without fields, which tests its presence.
            reader.skip_whitespace();
            SnbtParser::parse_for_commands(reader)?;
            ItemCheck::Has(component)
        } else {
            reader.set_cursor(start);
            return Err(ERROR_UNKNOWN_PREDICATE.create(reader, TextComponent::text(id)));
        }
    } else if let Some(component) = component {
        if skip_symbol(reader, '=') {
            ItemCheck::Equals(component, read_component_value(reader, component)?)
        } else {
            ItemCheck::Has(component)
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

pub struct ItemPredicateArgumentType;

impl<S: crate::source::CommandSource> ArgumentType<S> for ItemPredicateArgumentType {
    type Item = ItemPredicate;

    fn parse(&self, reader: &mut StringReader) -> Result<Self::Item, CommandSyntaxError> {
        let items = if reader.peek() == Some('#') {
            reader.skip();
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
            read_conditions(reader)?
        } else {
            Vec::new()
        };
        Ok(ItemPredicate { items, conditions })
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
        builder.build()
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
    use pumpkin_data::data_component_impl::CustomDataImpl;
    use pumpkin_nbt::compound::NbtCompound;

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
}
