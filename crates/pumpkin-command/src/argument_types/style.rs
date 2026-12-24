use pumpkin_data::translation;
use pumpkin_util::text::TextComponent;
use pumpkin_util::text::style::Style;

use crate::argument_types::argument_type::{ArgumentType, JavaClientArgumentType};
use crate::context::command_context::CommandContext;
use crate::errors::command_syntax_error::CommandSyntaxError;
use crate::errors::error_types::CommandErrorType;
use crate::snbt::SnbtParser;
use crate::string_reader::StringReader;
use crate::suggestion::suggestions::{Suggestions, SuggestionsBuilder};

const ERROR_INVALID_STYLE: CommandErrorType<1> = CommandErrorType::new(
    translation::java::ARGUMENT_STYLE_INVALID,
    translation::java::ARGUMENT_STYLE_INVALID,
);

/// The style of a text component without its text, as SNBT.
#[derive(Clone, Copy)]
pub struct StyleArgumentType;

impl<S: crate::source::CommandSource> ArgumentType<S> for StyleArgumentType {
    type Item = Style;

    fn parse(&self, reader: &mut StringReader) -> Result<Self::Item, CommandSyntaxError> {
        let start = reader.cursor();
        let tag = SnbtParser::parse_for_commands(reader)?;
        Style::try_from_nbt(&tag).map_err(|error| {
            reader.set_cursor(start);
            ERROR_INVALID_STYLE.create(reader, TextComponent::text(error.to_string()))
        })
    }

    fn client_side_parser(&'_ self) -> JavaClientArgumentType {
        JavaClientArgumentType::Style
    }

    fn list_suggestions(
        &self,
        _context: &CommandContext<S>,
        builder: SuggestionsBuilder,
    ) -> Suggestions {
        SnbtParser::parse_for_suggestions(builder)
    }

    fn examples(&self) -> Vec<String> {
        examples!("{bold: true}", "{color: 'red'}", "{}")
    }
}

impl StyleArgumentType {
    pub fn get<S: crate::source::CommandSource>(
        context: &CommandContext<S>,
        name: &str,
    ) -> Result<Style, CommandSyntaxError> {
        context.get_argument::<Style>(name).cloned()
    }
}

#[cfg(test)]
mod tests {
    use pumpkin_util::text::color::NamedColor;

    use super::*;

    #[test]
    fn styles_are_compounds() {
        let mut reader = StringReader::new("{bold: true, color: 'red'}");
        let red = Style::default().color_named(NamedColor::Red).bold();
        assert_parse_ok_reset!(&mut reader, StyleArgumentType, red);
        let mut reader = StringReader::new("{}");
        assert_parse_ok_reset!(&mut reader, StyleArgumentType, Style::default());

        for input in ["{color: nope}", "[]", "red"] {
            let mut reader = StringReader::new(input);
            let error =
                ArgumentType::<crate::source::DummySource>::parse(&StyleArgumentType, &mut reader)
                    .unwrap_err();
            assert!(error.is(&ERROR_INVALID_STYLE), "{input}");
            // The error points at the style, not behind it.
            assert_eq!(reader.cursor(), 0, "{input}");
        }
    }
}
