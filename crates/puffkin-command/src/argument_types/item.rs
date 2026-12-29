use std::borrow::Cow;

use puffkin_data::data_component::DataComponent;
use puffkin_data::data_component_impl::{DataComponentImpl, read_data};
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::translation;
use puffkin_nbt::tag::NbtTag;
use puffkin_protocol::java::client::play::SuggestionProviders;
use puffkin_util::identifier::Identifier;
use puffkin_util::text::TextComponent;

use crate::argument_types::FromStringReader;
use crate::argument_types::argument_type::{ArgumentType, JavaClientArgumentType};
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
pub const ERROR_UNKNOWN_COMPONENT: CommandErrorType<1> = CommandErrorType::new(
    translation::java::ARGUMENTS_ITEM_COMPONENT_UNKNOWN,
    translation::java::ARGUMENTS_ITEM_COMPONENT_UNKNOWN,
);
pub const ERROR_MALFORMED_COMPONENT: CommandErrorType<2> = CommandErrorType::new(
    translation::java::ARGUMENTS_ITEM_COMPONENT_MALFORMED,
    translation::java::ARGUMENTS_ITEM_COMPONENT_MALFORMED,
);
pub const ERROR_EXPECTED_COMPONENT: CommandErrorType<0> = CommandErrorType::new(
    translation::java::ARGUMENTS_ITEM_COMPONENT_EXPECTED,
    translation::java::ARGUMENTS_ITEM_COMPONENT_EXPECTED,
);
pub const ERROR_REPEATED_COMPONENT: CommandErrorType<1> = CommandErrorType::new(
    translation::java::ARGUMENTS_ITEM_COMPONENT_REPEATED,
    translation::java::ARGUMENTS_ITEM_COMPONENT_REPEATED,
);

type ComponentPatch = Vec<(DataComponent, Option<Box<dyn DataComponentImpl>>)>;

/// What can come next where the reader stands (`ItemParser.Visitor.visitSuggestions`).
#[derive(Clone, Copy)]
enum Expected {
    Nothing,
    Item,
    StartComponents,
    ComponentAssignmentOrRemoval,
    Component,
    Assignment,
    NextOrEndComponents,
}

impl Expected {
    fn suggest(self, builder: SuggestionsBuilder) -> SuggestionsBuilder {
        let symbols = |builder: SuggestionsBuilder, symbols: &[&str]| {
            let at_end = builder.remaining().is_empty();
            let symbols = symbols.iter().copied().filter(|_| at_end);
            symbols.fold(builder, SuggestionsBuilder::suggest)
        };
        match self {
            Self::Nothing => builder,
            Self::Item => builder.filter_and_suggest_resources("", item_names()),
            Self::StartComponents => symbols(builder, &["["]),
            Self::ComponentAssignmentOrRemoval => {
                let assignments = component_names().map(|name| format!("{name}="));
                builder
                    .suggest("!")
                    .filter_and_suggest_resources("", assignments)
            }
            Self::Component => builder.filter_and_suggest_resources("", component_names()),
            Self::Assignment => symbols(builder, &["="]),
            Self::NextOrEndComponents => symbols(builder, &[",", "]"]),
        }
    }
}

pub(super) fn item_names() -> impl Iterator<Item = Cow<'static, str>> {
    Item::all().map(Item::full_name)
}

/// The components that commands can name.
pub(super) fn component_names() -> impl Iterator<Item = &'static str> {
    (0..=u8::MAX)
        .map_while(DataComponent::try_from_id)
        .filter(|component| !component.is_transient())
        .map(DataComponent::to_name)
}

fn read_stack(
    reader: &mut StringReader,
    next: &mut Expected,
) -> Result<ItemStack, CommandSyntaxError> {
    *next = Expected::Item;
    let start = reader.cursor();
    while let Some(c) = reader.peek() {
        if c.is_alphanumeric() || c == '_' || c == ':' || c == '/' || c == '.' || c == '-' {
            reader.skip();
        } else {
            break;
        }
    }
    let raw_id = reader.string()[start..reader.cursor()].to_owned();
    let item = Item::from_registry_key(&raw_id).ok_or_else(|| {
        let full_name = if raw_id.contains(':') {
            raw_id
        } else {
            format!("minecraft:{raw_id}")
        };
        reader.set_cursor(start);
        ERROR_UNKNOWN_ITEM.create(reader, TextComponent::text(full_name))
    })?;

    let mut stack = ItemStack::new(1, item);
    *next = Expected::StartComponents;
    if reader.peek() == Some('[') {
        stack.patch = read_components(reader, next)?;
    }
    Ok(stack)
}

/// `ItemParser.fillSuggestions`: whatever could follow where reading ends.
fn suggest_stack(builder: &SuggestionsBuilder) -> Suggestions {
    let mut reader = StringReader::new(builder.input.as_str());
    reader.set_cursor(builder.start);
    let mut next = Expected::Nothing;
    let _ = read_stack(&mut reader, &mut next);
    next.suggest(builder.create_offset(reader.cursor())).build()
}

fn read_components(
    reader: &mut StringReader,
    next: &mut Expected,
) -> Result<ComponentPatch, CommandSyntaxError> {
    reader.expect('[')?;
    *next = Expected::ComponentAssignmentOrRemoval;
    let mut patch: ComponentPatch = Vec::new();
    while reader.can_read_char() && reader.peek() != Some(']') {
        reader.skip_whitespace();
        let removal = reader.peek() == Some('!');
        if removal {
            reader.skip();
            *next = Expected::Component;
        }
        let component = read_component_type(reader)?;
        if patch.iter().any(|(visited, _)| *visited == component) {
            return Err(ERROR_REPEATED_COMPONENT
                .create_without_context(TextComponent::text(component.to_name())));
        }
        if removal {
            patch.push((component, None));
        } else {
            *next = Expected::Assignment;
            reader.skip_whitespace();
            reader.expect('=')?;
            *next = Expected::Nothing;
            patch.push((component, Some(read_component_value(reader, component)?)));
        }
        reader.skip_whitespace();
        *next = Expected::NextOrEndComponents;
        if reader.peek() != Some(',') {
            break;
        }
        reader.skip();
        reader.skip_whitespace();
        *next = Expected::ComponentAssignmentOrRemoval;
        if !reader.can_read_char() {
            return Err(ERROR_EXPECTED_COMPONENT.create(reader));
        }
    }
    reader.expect(']')?;
    *next = Expected::Nothing;
    Ok(patch)
}

pub(super) fn read_component_value(
    reader: &mut StringReader,
    component: DataComponent,
) -> Result<Box<dyn DataComponentImpl>, CommandSyntaxError> {
    reader.skip_whitespace();
    let start = reader.cursor();
    let mut tag = SnbtParser::parse_for_commands(reader)?;
    let end = reader.cursor();
    if component == DataComponent::CustomData {
        tag = parse_custom_data(tag);
    }
    read_data(component, &tag).ok_or_else(|| {
        reader.set_cursor(start);
        ERROR_MALFORMED_COMPONENT.create(
            reader,
            TextComponent::text(component.to_name()),
            TextComponent::text(reader.string()[start..end].to_string()),
        )
    })
}

/// `CustomData.CODEC` also reads a compound written as an SNBT string.
pub(super) fn parse_custom_data(tag: NbtTag) -> NbtTag {
    if let NbtTag::String(snbt) = &tag {
        let mut snbt = StringReader::new(snbt.to_string());
        let parsed = SnbtParser::parse_for_commands(&mut snbt);
        snbt.skip_whitespace();
        if let Ok(parsed) = parsed
            && !snbt.can_read_char()
        {
            return parsed;
        }
    }
    tag
}

fn read_component_type(reader: &mut StringReader) -> Result<DataComponent, CommandSyntaxError> {
    if !reader.can_read_char() {
        return Err(ERROR_EXPECTED_COMPONENT.create(reader));
    }
    let start = reader.cursor();
    let id = Identifier::from_reader(reader)?;
    DataComponent::try_from_name(&id.to_string()).ok_or_else(|| {
        reader.set_cursor(start);
        ERROR_UNKNOWN_COMPONENT.create(reader, TextComponent::text(id.to_string()))
    })
}

#[derive(Clone, Copy)]
pub struct ItemStackArgumentType;

impl<S: crate::source::CommandSource> ArgumentType<S> for ItemStackArgumentType {
    type Item = ItemStack;

    fn parse(&self, reader: &mut StringReader) -> Result<Self::Item, CommandSyntaxError> {
        read_stack(reader, &mut Expected::Nothing)
    }

    fn client_side_parser(&'_ self) -> JavaClientArgumentType {
        JavaClientArgumentType::ItemStack
    }

    fn list_suggestions(
        &self,
        _context: &CommandContext<S>,
        builder: SuggestionsBuilder,
    ) -> Suggestions {
        suggest_stack(&builder)
    }

    /// Clients only know the items of the game.
    fn override_suggestion_providers(&self) -> Option<SuggestionProviders> {
        Some(SuggestionProviders::AskServer)
    }
}

impl ItemStackArgumentType {
    pub fn get<S: crate::source::CommandSource>(
        context: &CommandContext<S>,
        name: &str,
    ) -> Result<ItemStack, CommandSyntaxError> {
        context.get_argument::<ItemStack>(name).cloned()
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::source::DummySource;
    use crate::suggestion::Suggestion;
    use puffkin_data::custom_item;
    use puffkin_data::data_component_impl::{CustomDataImpl, CustomNameImpl};

    fn parse(input: &str) -> Result<ItemStack, CommandSyntaxError> {
        ArgumentType::<DummySource>::parse(&ItemStackArgumentType, &mut StringReader::new(input))
    }

    #[test]
    fn components_with_slashes_parse() {
        let stack = parse("salmon_spawn_egg[salmon/size=\"large\",!max_stack_size]").unwrap();
        assert_eq!(stack.patch.len(), 2);
        assert_eq!(stack.patch[0].0, DataComponent::SalmonSize);
        assert!(stack.patch[1].1.is_none());
    }

    #[test]
    fn bad_component_input_errors_instead_of_looping() {
        assert!(parse("salmon_spawn_egg[salmon/size]").is_err());
        assert!(parse("salmon_spawn_egg[not/a_component=1]").is_err());
        assert!(parse("salmon_spawn_egg[salmon/size=\"large\",").is_err());
        assert!(parse("salmon_spawn_egg[%]").is_err());
    }

    #[test]
    fn styled_names_and_custom_data_strings_parse() {
        let stack = parse(
            "paper[lore=[{text:\"a\",color:\"red\"}],custom_name={text:\"Named\",italic:false}]",
        )
        .unwrap();
        assert_eq!(stack.patch.len(), 2);
        let name = stack.get_data_component::<CustomNameImpl>().unwrap();
        assert_eq!(name.name.clone().get_text(), "Named");
        assert_eq!(name.name.0.style.italic, Some(false));

        let stack = parse("paper[custom_data=\"{a:1}\"]").unwrap();
        let custom_data = stack.get_data_component::<CustomDataImpl>().unwrap();
        assert_eq!(custom_data.data.get_int("a"), Some(1));
        assert!(parse("paper[custom_data=\"{a:1}{b:2}\"]").is_err());
    }

    #[test]
    fn rejects_enchantment_levels_outside_vanilla_range() {
        assert!(parse("trident[minecraft:enchantments={riptide:0}]").is_err());
        assert!(parse("trident[minecraft:enchantments={riptide:2000}]").is_err());
        assert!(parse("enchanted_book[minecraft:stored_enchantments={mending:2000}]").is_err());
    }

    #[test]
    fn accepts_enchantment_levels_at_vanilla_limit() {
        assert!(parse("trident[minecraft:enchantments={riptide:255}]").is_ok());
        assert!(parse("enchanted_book[minecraft:stored_enchantments={mending:255}]").is_ok());
    }

    fn suggest(input: &str) -> (usize, String) {
        let suggestions = suggest_stack(&SuggestionsBuilder::new(input, 0));
        let texts: Vec<String> = suggestions
            .suggestions
            .iter()
            .map(Suggestion::text_as_string)
            .collect();
        (suggestions.range.start, texts.join(" "))
    }

    /// The expected answers are those of vanilla's `ItemArgument`.
    #[test]
    fn suggests_items_and_components() {
        for (input, start, expected) in [
            (
                "stic",
                0,
                "minecraft:carrot_on_a_stick minecraft:debug_stick minecraft:stick \
                 minecraft:sticky_piston minecraft:warped_fungus_on_a_stick",
            ),
            (
                "minecraft:stic",
                0,
                "minecraft:stick minecraft:sticky_piston",
            ),
            ("stick", 5, "["),
            (
                "stone[dam",
                6,
                "! minecraft:damage= minecraft:damage_resistant= minecraft:damage_type= \
                 minecraft:max_damage=",
            ),
            (
                "stone[!dam",
                7,
                "minecraft:damage minecraft:damage_resistant minecraft:damage_type \
                 minecraft:max_damage",
            ),
            ("stone[!damage", 13, ", ]"),
            ("stone[damage", 12, "="),
            ("stone[damage=", 0, ""),
            ("stone[damage=x", 0, ""),
            ("stone[damage = 1 ", 17, ", ]"),
            (
                "stone[damage=1,max",
                15,
                "! minecraft:max_damage= minecraft:max_stack_size=",
            ),
            ("stone[damage=1]", 0, ""),
            ("stone[creative_slot", 6, "!"),
            ("nothing_like_this", 0, ""),
        ] {
            assert_eq!(suggest(input), (start, expected.to_owned()), "{input}");
        }
    }

    #[test]
    fn suggests_items_of_data_packs() {
        custom_item::add("my_plugin:ruby", &Item::EMERALD, Vec::new(), None).unwrap();
        for input in ["rub", "my_pl", "my_plugin:r"] {
            assert_eq!(suggest(input), (0, "my_plugin:ruby".to_owned()), "{input}");
        }
        let (_, all) = suggest("");
        assert!(all.starts_with("minecraft:") && all.ends_with(" my_plugin:ruby"));
        // Stands for an item that is gone
        assert!(!all.contains("puffkin:"));
    }
}
