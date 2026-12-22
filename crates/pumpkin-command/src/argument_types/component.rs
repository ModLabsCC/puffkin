use pumpkin_data::translation;
use pumpkin_util::text::TextComponent;

use crate::argument_types::argument_type::{ArgumentType, JavaClientArgumentType};
use crate::context::command_context::CommandContext;
use crate::errors::command_syntax_error::CommandSyntaxError;
use crate::errors::error_types::CommandErrorType;
use crate::snbt::SnbtParser;
use crate::string_reader::StringReader;
use crate::suggestion::suggestions::{Suggestions, SuggestionsBuilder};

pub const ERROR_INVALID_JSON: CommandErrorType<1> = CommandErrorType::new(
    translation::java::ARGUMENT_COMPONENT_INVALID,
    translation::java::ARGUMENT_COMPONENT_INVALID,
);

#[derive(Clone, Copy)]
pub struct ComponentArgumentType;

impl<S: crate::source::CommandSource> ArgumentType<S> for ComponentArgumentType {
    type Item = TextComponent;

    fn parse(&self, reader: &mut StringReader) -> Result<Self::Item, CommandSyntaxError> {
        let tag = SnbtParser::parse_for_commands(reader)?;
        TextComponent::try_from_nbt(&tag).map_err(|error| {
            ERROR_INVALID_JSON.create(reader, TextComponent::text(error.to_string()))
        })
    }

    fn client_side_parser(&'_ self) -> JavaClientArgumentType {
        JavaClientArgumentType::Component
    }

    fn list_suggestions(
        &self,
        _context: &CommandContext<S>,
        builder: SuggestionsBuilder,
    ) -> Suggestions {
        SnbtParser::parse_for_suggestions(builder)
    }
}

impl ComponentArgumentType {
    pub fn get<S: crate::source::CommandSource>(
        context: &CommandContext<S>,
        name: &str,
    ) -> Result<TextComponent, CommandSyntaxError> {
        context.get_argument::<TextComponent>(name).cloned()
    }
}

#[cfg(test)]
mod tests {
    use pumpkin_util::text::color::{Color, NamedColor};

    use super::*;

    fn parse(input: &str) -> Result<TextComponent, CommandSyntaxError> {
        let mut reader = StringReader::new(input);
        let component =
            ArgumentType::<crate::source::DummySource>::parse(&ComponentArgumentType, &mut reader)?;
        assert!(!reader.can_read_char());
        Ok(component)
    }

    #[test]
    fn components_are_snbt_or_json() {
        let expected = TextComponent::text("hi")
            .color(Color::Named(NamedColor::Red))
            .bold();
        for input in [
            r#"{"text":"hi","color":"red","bold":true}"#,
            "{text:hi,color:'red',bold:1b}",
        ] {
            assert_eq!(parse(input).unwrap(), expected);
        }
        assert_eq!(parse("\"hi\"").unwrap(), TextComponent::text("hi"));
        assert_eq!(parse(r#"["a",{text:b}]"#).unwrap().get_text(), "ab");
    }

    #[test]
    fn broken_components_are_errors() {
        for input in ["{", "{color:red}", "{text:a,color:nope}", "[]", "5"] {
            assert!(parse(input).is_err(), "{input}");
        }
    }

    #[test]
    fn deeply_nested_components_are_parsed() {
        let depth = 200;
        let input = "{text:a,extra:[".repeat(depth) + "b" + &"]}".repeat(depth);
        assert_eq!(parse(&input).unwrap().get_text(), "a".repeat(depth) + "b");
    }
}
