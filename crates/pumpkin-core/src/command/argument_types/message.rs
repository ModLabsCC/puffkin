use pumpkin_data::translation;
use pumpkin_util::text::TextComponent;

use crate::command::argument_types::argument_type::{ArgumentType, JavaClientArgumentType};
use crate::command::argument_types::entity::ENTITY_SELECTOR_PERMISSION;
use crate::command::argument_types::entity_selector::EntitySelector;
use crate::command::argument_types::entity_selector::parser::{
    EntitySelectorParser, MISSING_SELECTOR_TYPE_ERROR_TYPE, UNKNOWN_SELECTOR_TYPE_ERROR_TYPE,
};
use crate::command::context::command_context::CommandContext;
use crate::command::context::command_source::CommandSource;
use crate::command::errors::command_syntax_error::CommandSyntaxError;
use crate::command::errors::error_types::{AnyCommandErrorType, CommandErrorType};
use crate::command::string_reader::StringReader;

const MAX_LENGTH: usize = 256;

const TOO_LONG_ERROR_TYPE: CommandErrorType<2> = CommandErrorType::new(
    translation::java::ARGUMENT_MESSAGE_TOO_LONG,
    translation::java::ARGUMENT_MESSAGE_TOO_LONG,
);

/// The rest of the line, with any entity selectors in it replaced by the names of what they select.
pub struct MessageArgumentType;

/// A parsed message and the selectors found in it.
pub struct Message {
    text: String,
    parts: Vec<MessagePart>,
}

struct MessagePart {
    /// Byte offsets of the selector in the message text.
    start: usize,
    end: usize,
    selector: EntitySelector,
}

impl Message {
    fn parse(reader: &mut StringReader, allow_selectors: bool) -> Result<Self, CommandSyntaxError> {
        let text = reader.remaining_part().to_owned();
        let length = text.encode_utf16().count();
        if length > MAX_LENGTH {
            return Err(TOO_LONG_ERROR_TYPE.create_without_context(
                TextComponent::text(length.to_string()),
                TextComponent::text(MAX_LENGTH.to_string()),
            ));
        }

        let mut parts = Vec::new();
        if !allow_selectors {
            reader.set_cursor(reader.total_length());
            return Ok(Self { text, parts });
        }

        let offset = reader.cursor();
        while let Some(next) = reader.peek() {
            if next != '@' {
                reader.skip();
                continue;
            }
            let start = reader.cursor();
            match EntitySelectorParser::new(reader, true).parse_and_consume() {
                Ok(selector) => parts.push(MessagePart {
                    start: start - offset,
                    end: reader.cursor() - offset,
                    selector,
                }),
                Err(error) if is_plain_at_sign(&error) => reader.set_cursor(start + 1),
                Err(error) => return Err(error),
            }
        }
        Ok(Self { text, parts })
    }

    /// The message as `source` sends it.
    pub fn resolve(&self, source: &CommandSource) -> Result<TextComponent, CommandSyntaxError> {
        let (Some(first), true) = (
            self.parts.first(),
            source.has_permission(ENTITY_SELECTOR_PERMISSION),
        ) else {
            return Ok(TextComponent::text(self.text.clone()));
        };

        let mut result = TextComponent::text(self.text[..first.start].to_owned());
        let mut read_to = first.start;
        for part in &self.parts {
            let names = EntitySelector::join_names(&part.selector.find_entities(source)?);
            if read_to < part.start {
                result = result.add_text(self.text[read_to..part.start].to_owned());
            }
            result = result.add_child(names);
            read_to = part.end;
        }
        if read_to < self.text.len() {
            result = result.add_text(self.text[read_to..].to_owned());
        }
        Ok(result)
    }
}

/// An `@` that starts no selector, as in an email address.
fn is_plain_at_sign(error: &CommandSyntaxError) -> bool {
    let is = |error_type: &'static dyn AnyCommandErrorType| error.error_type == error_type;
    is(&MISSING_SELECTOR_TYPE_ERROR_TYPE) || is(&UNKNOWN_SELECTOR_TYPE_ERROR_TYPE)
}

impl ArgumentType<CommandSource> for MessageArgumentType {
    type Item = Message;

    fn parse(&self, reader: &mut StringReader) -> Result<Self::Item, CommandSyntaxError> {
        Message::parse(reader, true)
    }

    fn parse_with_source(
        &self,
        reader: &mut StringReader,
        source: &CommandSource,
    ) -> Result<Self::Item, CommandSyntaxError> {
        Message::parse(reader, source.has_permission(ENTITY_SELECTOR_PERMISSION))
    }

    fn client_side_parser(&self) -> JavaClientArgumentType {
        JavaClientArgumentType::Message
    }

    fn examples(&self) -> Vec<String> {
        examples!("Hello world!", "foo", "@e", "Hello @p :)")
    }
}

impl MessageArgumentType {
    /// The message argument `name`, with its selectors resolved for the command's source.
    pub fn get(context: &CommandContext, name: &str) -> Result<TextComponent, CommandSyntaxError> {
        context
            .get_argument::<Message>(name)?
            .resolve(&context.source)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn selectors(input: &str) -> Result<Vec<&str>, CommandSyntaxError> {
        let message = Message::parse(&mut StringReader::new(input), true)?;
        Ok(message
            .parts
            .iter()
            .map(|part| &input[part.start..part.end])
            .collect())
    }

    #[test]
    fn finds_selectors_between_text() {
        assert_eq!(
            selectors("é @e[type=villager, limit=2] and @a!").unwrap(),
            ["@e[type=villager, limit=2]", "@a"]
        );
    }

    #[test]
    fn plain_at_signs_are_text() {
        assert!(selectors("mail me@home.example @ 5 @").unwrap().is_empty());
    }

    #[test]
    fn broken_selector_options_are_errors() {
        assert!(selectors("hi @e[type=not_an_entity]").is_err());
        assert!(selectors("hi @e[").is_err());
    }

    #[test]
    fn selectors_stay_text_without_permission() {
        let mut reader = StringReader::new("hi @e[");
        let message = Message::parse(&mut reader, false).unwrap();
        assert!(message.parts.is_empty());
        assert!(!reader.can_read_char());
    }

    #[test]
    fn length_is_limited_like_vanilla() {
        assert!(selectors(&"a".repeat(MAX_LENGTH)).is_ok());
        assert!(selectors(&"a".repeat(MAX_LENGTH + 1)).is_err());
    }
}
