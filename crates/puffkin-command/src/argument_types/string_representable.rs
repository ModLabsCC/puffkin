use puffkin_data::translation;
use puffkin_util::text::TextComponent;

use crate::errors::command_syntax_error::CommandSyntaxError;
use crate::errors::error_types::CommandErrorType;
use crate::string_reader::StringReader;

/// `StringRepresentableArgument.ERROR_INVALID_VALUE`
pub const ERROR_INVALID_VALUE: CommandErrorType<1> = CommandErrorType::new(
    translation::java::ARGUMENT_ENUM_INVALID,
    translation::java::ARGUMENT_ENUM_INVALID,
);

/// Reads the name of one of `values`, `StringRepresentableArgument.parse`.
pub fn parse_name<T: Copy>(
    reader: &mut StringReader,
    values: &[(&str, T)],
) -> Result<T, CommandSyntaxError> {
    let id = reader.read_unquoted_string();
    values
        .iter()
        .find(|(name, _)| *name == id)
        .map(|(_, value)| *value)
        .ok_or_else(|| ERROR_INVALID_VALUE.create(reader, TextComponent::text(id)))
}
