use pumpkin_data::command_registry::context_key_set;
use pumpkin_data::translation;
use pumpkin_nbt::tag::NbtTag;
use pumpkin_util::identifier::Identifier;
use pumpkin_util::loot_table::parser::parse_condition;
use pumpkin_util::text::TextComponent;
use serde_json::Value;

use crate::command::CommandSource;
use crate::command::argument_types::FromStringReader;
use crate::command::argument_types::argument_type::{ArgumentType, JavaClientArgumentType};
use crate::command::context::command_context::CommandContext;
use crate::command::errors::command_syntax_error::CommandSyntaxError;
use crate::command::errors::error_types::CommandErrorType;
use crate::command::snbt::SnbtParser;
use crate::command::string_reader::StringReader;
use crate::command::suggestion::suggestions::{Suggestions, SuggestionsBuilder};
use crate::world::loot::{
    LootContextParameters, evaluate_known_predicate, evaluate_predicate_value,
};

/// `ResourceOrIdArgument.ERROR_FAILED_TO_PARSE`
const ERROR_FAILED_TO_PARSE: CommandErrorType<1> = CommandErrorType::new(
    translation::java::ARGUMENT_RESOURCE_OR_ID_FAILED_TO_PARSE,
    translation::java::ARGUMENT_RESOURCE_OR_ID_FAILED_TO_PARSE,
);

/// `ResourceOrIdArgument.ERROR_NO_SUCH_ELEMENT`
const ERROR_NO_SUCH_ELEMENT: CommandErrorType<2> = CommandErrorType::new(
    translation::java::ARGUMENT_RESOURCE_OR_ID_NO_SUCH_ELEMENT,
    translation::java::ARGUMENT_RESOURCE_OR_ID_NO_SUCH_ELEMENT,
);

const PREDICATE_REGISTRY: &str = "minecraft:predicate";

/// A loot condition from a data pack or written into the command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LootPredicate {
    Reference(Identifier),
    Inline(Value),
}

impl LootPredicate {
    pub fn test(&self, params: &LootContextParameters<'_>) -> Result<bool, CommandSyntaxError> {
        match self {
            Self::Reference(id) => {
                evaluate_known_predicate(&id.to_string(), params).ok_or_else(|| {
                    ERROR_NO_SUCH_ELEMENT.create_without_context(
                        TextComponent::text(id.to_string()),
                        TextComponent::text(PREDICATE_REGISTRY),
                    )
                })
            }
            Self::Inline(condition) => Ok(evaluate_predicate_value(condition, params)),
        }
    }
}

/// Parses a [`LootPredicate`].
pub struct LootPredicateArgumentType;

impl ArgumentType<CommandSource> for LootPredicateArgumentType {
    type Item = LootPredicate;

    fn parse(&self, reader: &mut StringReader) -> Result<Self::Item, CommandSyntaxError> {
        if !matches!(reader.peek(), Some('{' | '[')) {
            return Identifier::from_reader(reader).map(LootPredicate::Reference);
        }
        let condition = to_json(&SnbtParser::parse_for_commands(reader)?);
        if parse_condition(&condition).is_none() {
            return Err(
                ERROR_FAILED_TO_PARSE.create(reader, TextComponent::text(condition.to_string()))
            );
        }
        Ok(LootPredicate::Inline(condition))
    }

    fn client_side_parser(&'_ self) -> JavaClientArgumentType {
        JavaClientArgumentType::LootPredicate {
            context: context_key_set::COMMAND_PREDICATE,
        }
    }

    fn list_suggestions(
        &self,
        context: &CommandContext,
        builder: SuggestionsBuilder,
    ) -> Suggestions {
        builder
            .filter_and_suggest_iter(context.server().datapack_manager.get_predicate_ids())
            .build()
    }

    fn examples(&self) -> Vec<String> {
        examples!("foo", "foo:bar", "{condition:random_chance,chance:0.5}")
    }
}

impl LootPredicateArgumentType {
    pub fn get<'a>(
        context: &'a CommandContext,
        name: &str,
    ) -> Result<&'a LootPredicate, CommandSyntaxError> {
        context.get_argument(name)
    }
}

/// The JSON form of an inline condition, as data packs have it.
fn to_json(tag: &NbtTag) -> Value {
    match tag {
        NbtTag::End => Value::Null,
        // SNBT reads `true` and `false` as bytes.
        NbtTag::Byte(value @ (0 | 1)) => Value::Bool(*value == 1),
        NbtTag::Byte(value) => Value::from(*value),
        NbtTag::Short(value) => Value::from(*value),
        NbtTag::Int(value) => Value::from(*value),
        NbtTag::Long(value) => Value::from(*value),
        NbtTag::Float(value) => Value::from(*value),
        NbtTag::Double(value) => Value::from(*value),
        NbtTag::String(value) => Value::from(value.as_ref()),
        NbtTag::ByteArray(values) => values.iter().copied().collect(),
        NbtTag::IntArray(values) => values.iter().copied().collect(),
        NbtTag::LongArray(values) => values.iter().copied().collect(),
        NbtTag::List(values) => values.iter().map(to_json).collect(),
        NbtTag::Compound(compound) => compound
            .child_tags
            .iter()
            .map(|(key, value)| {
                let value = match (key.as_ref(), value) {
                    // `NbtPredicate` and `CustomData` also read SNBT, which keeps the number types.
                    ("nbt" | "custom_data" | "minecraft:custom_data", NbtTag::Compound(_)) => {
                        Value::from(value.to_string())
                    }
                    _ => to_json(value),
                };
                (key.to_string(), value)
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn parse(input: &str) -> Result<LootPredicate, CommandSyntaxError> {
        LootPredicateArgumentType.parse(&mut StringReader::new(input))
    }

    #[test]
    fn inline_conditions_become_json() {
        assert_eq!(
            parse(
                "{condition:entity_properties,entity:this,predicate:{\
                 flags:{is_sneaking:true},nbt:{Air:3s},slots:{\"weapon.mainhand\":{\
                 count:2,predicates:{\"minecraft:custom_data\":{nbt:{a:1b}}}}}}}"
            )
            .unwrap(),
            LootPredicate::Inline(json!({
                "condition": "entity_properties",
                "entity": "this",
                "predicate": {
                    "flags": {"is_sneaking": true},
                    "nbt": "{Air: 3s}",
                    "slots": {"weapon.mainhand": {
                        "count": 2,
                        "predicates": {"minecraft:custom_data": "{nbt: {a: 1b}}"},
                    }},
                },
            }))
        );
        assert!(parse("[\"test:cave\",{condition:random_chance,chance:0.5f}]").is_ok());
    }

    #[test]
    fn ids_and_broken_conditions() {
        assert_eq!(
            parse("test:cave").unwrap(),
            LootPredicate::Reference(Identifier::parse("test:cave").unwrap())
        );
        assert!(
            parse("{condition:no_such_condition}")
                .unwrap_err()
                .is(&ERROR_FAILED_TO_PARSE)
        );
    }
}
