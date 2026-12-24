//! Function lines that start with `$`, vanilla's `MacroFunction` and `StringTemplate`.

use puffkin_data::translation;
use puffkin_nbt::NbtCompound;
use puffkin_nbt::tag::NbtTag;
use puffkin_util::text::TextComponent;

use super::function_loader::MAX_COMMAND_LENGTH;
use crate::command::context::command_source::CommandSource;
use crate::command::node::dispatcher::{CommandDispatcher, ParsingResult};

pub(super) const MACRO_PREFIX: char = '$';

/// The fraction digits of vanilla's `MacroFunction.DECIMAL_FORMAT`.
const MAX_FRACTION_DIGITS: usize = 15;

/// A line that is ready to run. Macros are parsed before the first line runs, like in vanilla.
pub(super) enum FunctionLine<'a> {
    Plain(&'a str),
    Macro(Box<ParsingResult<'a, CommandSource>>),
}

/// Puts the arguments into the macros of a function, or says why that is not possible.
pub(super) fn instantiate<'a>(
    dispatcher: &'a CommandDispatcher,
    source: &CommandSource,
    function: &str,
    lines: &'a [String],
    arguments: Option<&NbtCompound>,
) -> Result<Vec<FunctionLine<'a>>, TextComponent> {
    lines
        .iter()
        .map(|line| {
            let Some(line) = line.strip_prefix(MACRO_PREFIX) else {
                return Ok(FunctionLine::Plain(line));
            };
            let arguments = arguments.ok_or_else(|| {
                TextComponent::translate_cross(
                    translation::java::COMMANDS_FUNCTION_ERROR_MISSING_ARGUMENTS,
                    translation::java::COMMANDS_FUNCTION_ERROR_MISSING_ARGUMENTS,
                    [TextComponent::text(function.to_string())],
                )
            })?;
            let command = StringTemplate::parse(line)
                .map_err(|reason| validation_error(function, reason))?
                .substitute(function, arguments)?;
            match dispatcher.parse_command(&command, source) {
                Ok(parsed) => Ok(FunctionLine::Macro(Box::new(parsed))),
                Err(error) => Err(TextComponent::translate_cross(
                    translation::java::COMMANDS_FUNCTION_ERROR_PARSE,
                    translation::java::COMMANDS_FUNCTION_ERROR_PARSE,
                    [
                        TextComponent::text(function.to_string()),
                        TextComponent::text(command),
                        error.message,
                    ],
                )),
            }
        })
        .collect()
}

fn validation_error(function: &str, reason: String) -> TextComponent {
    TextComponent::translate_cross(
        translation::java::COMMANDS_FUNCTION_ERROR_VALIDATION,
        translation::java::COMMANDS_FUNCTION_ERROR_VALIDATION,
        [
            TextComponent::text(function.to_string()),
            TextComponent::text(reason),
        ],
    )
}

/// A macro line split at its `$(variable)`s.
pub(super) struct StringTemplate<'a> {
    /// Every variable with the text in front of it.
    variables: Vec<(&'a str, &'a str)>,
    rest: &'a str,
}

impl<'a> StringTemplate<'a> {
    pub(super) fn parse(line: &'a str) -> Result<Self, String> {
        let mut variables = Vec::new();
        let mut rest = line;
        while let Some((before, after)) = rest.split_once("$(") {
            let Some((variable, after)) = after.split_once(')') else {
                return Err("Unterminated macro variable".to_string());
            };
            if !variable.chars().all(|c| c.is_alphanumeric() || c == '_') {
                return Err(format!("Invalid macro variable name '{variable}'"));
            }
            variables.push((before, variable));
            rest = after;
        }
        if variables.is_empty() {
            return Err("No variables in macro".to_string());
        }
        Ok(Self { variables, rest })
    }

    fn substitute(&self, function: &str, arguments: &NbtCompound) -> Result<String, TextComponent> {
        let mut command = String::new();
        let mut length = 0;
        let mut push = |text: &str| {
            command.push_str(text);
            length += text.encode_utf16().count();
            if length > MAX_COMMAND_LENGTH {
                return Err(validation_error(
                    function,
                    format!("Command too long: {length} characters"),
                ));
            }
            Ok(())
        };
        for (before, variable) in &self.variables {
            let argument = arguments.get(variable).ok_or_else(|| {
                TextComponent::translate_cross(
                    translation::java::COMMANDS_FUNCTION_ERROR_MISSING_ARGUMENT,
                    translation::java::COMMANDS_FUNCTION_ERROR_MISSING_ARGUMENT,
                    [
                        TextComponent::text(function.to_string()),
                        TextComponent::text((*variable).to_string()),
                    ],
                )
            })?;
            push(before)?;
            push(&stringify(argument))?;
        }
        push(self.rest)?;
        Ok(command)
    }
}

/// Numbers lose their type suffix and strings their quotes.
fn stringify(tag: &NbtTag) -> String {
    match tag {
        NbtTag::Float(value) => format_decimal(f64::from(*value)),
        NbtTag::Double(value) => format_decimal(*value),
        NbtTag::Byte(value) => value.to_string(),
        NbtTag::Short(value) => value.to_string(),
        NbtTag::Long(value) => value.to_string(),
        NbtTag::String(value) => value.to_string(),
        _ => tag.to_string(),
    }
}

/// Java's `DecimalFormat("#")`, which prints no zero in front of the decimal point.
fn format_decimal(value: f64) -> String {
    let mut text = value.to_string();
    if text
        .split_once('.')
        .is_some_and(|(_, fraction)| fraction.len() > MAX_FRACTION_DIGITS)
    {
        text = format!("{value:.MAX_FRACTION_DIGITS$}");
        text.truncate(text.trim_end_matches('0').trim_end_matches('.').len());
    }
    let (sign, digits) = text
        .strip_prefix('-')
        .map_or(("", text.as_str()), |digits| ("-", digits));
    let digits = if digits.starts_with("0.") {
        &digits[1..]
    } else {
        digits
    };
    format!("{sign}{digits}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn substitute(line: &str, arguments: &NbtCompound) -> Option<String> {
        StringTemplate::parse(line)
            .unwrap()
            .substitute("test:macro", arguments)
            .ok()
    }

    #[test]
    fn numbers_print_like_java() {
        for (value, expected) in [
            (64.1, "64.1"),
            (-12.0, "-12"),
            (0.5, ".5"),
            (-0.25, "-.25"),
            (0.0, "0"),
            (123_456.789, "123456.789"),
            (1.234_567_890_123_456_7, "1.234567890123457"),
            (1.0e-16, "0"),
            (1.0e20, "100000000000000000000"),
        ] {
            assert_eq!(format_decimal(value), expected, "{value}");
        }
        assert_eq!(stringify(&NbtTag::Float(0.1)), ".100000001490116");
        assert_eq!(stringify(&NbtTag::Byte(3)), "3");
        assert_eq!(stringify(&NbtTag::Long(-7)), "-7");
        assert_eq!(stringify(&NbtTag::String("a b".into())), "a b");
    }

    #[test]
    fn variables_are_replaced_once() {
        let mut arguments = NbtCompound::new();
        arguments.put_int("x_1", 5);
        arguments.put_string("name", "$(x_1)".to_string());

        assert_eq!(
            substitute("say $5 $(x_1)$(name) $", &arguments).as_deref(),
            Some("say $5 5$(x_1) $")
        );
        assert_eq!(substitute("say $(missing)", &arguments), None);
    }

    #[test]
    fn broken_macro_lines_are_refused() {
        for line in ["say hi", "say $x", "say $(x", "say $(a b)", "say $(a-b)"] {
            assert!(StringTemplate::parse(line).is_err(), "{line}");
        }
    }
}
